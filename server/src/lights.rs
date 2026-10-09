//! Cada luz: conexión persistente con reconexión, mapeo DP↔code y fundidos.

use crate::config::{self, DeviceConfig, FunctionSpec};
use crate::hub::{Hub, log};
use crate::js;
use crate::model::colour::{ColourVersion, Hsv, decode_colour, encode_colour, lerp_hsv};
use crate::tuya::device::{self, Command, DeviceOptions, Event, Session};
use crate::tuya::discovery::{Discovery, Found};
use futures::future::{BoxFuture, FutureExt, ready};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;
use tokio::sync::{Notify, broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

/// tuyapi no rechazaba connect() si el foco cortaba durante el handshake: timeout propio.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const RECONNECT: Duration = Duration::from_secs(10);
/// Backoff: si una lámpara no conecta (apagada de la llave, p. ej. luz baño) reintentamos
/// cada vez más espaciado hasta este tope, para no martillar la red ni inundar la terminal.
const RECONNECT_MAX: Duration = Duration::from_secs(5 * 60);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(6);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);
const FADE_STEP_MS: f64 = 90.0;
const FADE_MAX_STEPS: f64 = 30.0;
const FADE_CODES: [&str; 4] = ["bright_value_v2", "bright_value", "temp_value_v2", "temp_value"];
const COLOUR_CODES: [&str; 2] = ["colour_data_v2", "colour_data"];

// Mapeos por defecto para lámparas Tuya cuando no hay config de la nube.
const DEFAULT_DPS_V2: [(&str, &str); 7] = [
    ("20", "switch_led"),
    ("21", "work_mode"),
    ("22", "bright_value_v2"),
    ("23", "temp_value_v2"),
    ("24", "colour_data_v2"),
    ("25", "scene_data_v2"),
    ("26", "countdown_1"),
];
const DEFAULT_DPS_V1: [(&str, &str); 5] =
    [("1", "switch_led"), ("2", "work_mode"), ("3", "bright_value"), ("4", "temp_value"), ("5", "colour_data")];

pub type SetResult = Result<(), String>;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightSnapshot {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    pub version: String,
    pub online: bool,
    pub has_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub dps: IndexMap<String, String>,
    pub functions: IndexMap<String, FunctionSpec>,
    pub state: Map<String, Value>,
    pub raw_dps: Map<String, Value>,
}

/// `Boolean(state.switch_led ?? state.switch ?? fallback)`.
pub fn is_on(state: &Map<String, Value>, fallback: bool) -> bool {
    js::nullish(state.get("switch_led")).or_else(|| js::nullish(state.get("switch"))).map_or(fallback, js::truthy)
}

/// Con un anuncio UDP del foco, ¿hay que (re)conectar ya?
fn reconnect_now(phase: Phase, ip_changed: bool, since_last_attempt: Option<Duration>) -> bool {
    match phase {
        Phase::Connecting | Phase::Connected => ip_changed,
        Phase::Idle => true,
        // Se anuncia, así que está prendida: se reintenta ya en vez de esperar el backoff, pero
        // nunca más seguido que RECONNECT (si la conexión la tiene tomada la app Smart Life, no
        // hace falta pelearla cada pocos segundos).
        Phase::Backoff => ip_changed || since_last_attempt.is_none_or(|t| t >= RECONNECT),
    }
}

/// En qué anda el supervisor de la conexión.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Sin IP o sin key: espera.
    Idle,
    Connecting,
    Connected,
    /// Esperando para reintentar.
    Backoff,
}

struct LightState {
    cfg: DeviceConfig,
    ip: Option<String>,
    port: u16,
    online: bool,
    raw_dps: Map<String, Value>,
    phase: Phase,
    stopped: bool,
    fail_count: u32,
    backoff: Duration,
    session: Option<mpsc::UnboundedSender<Command>>,
    /// Si está prendida, según lo último que se supo; `None` sin datos (desconectada).
    power: Option<bool>,
    /// Cuándo fue el último intento de conexión.
    last_attempt: Option<tokio::time::Instant>,
}

impl LightState {
    fn dp_map(&self) -> IndexMap<String, String> {
        if !self.cfg.dps.is_empty() {
            return self.cfg.dps.clone();
        }
        let defaults: &[(&str, &str)] = if self.raw_dps.contains_key("20") {
            &DEFAULT_DPS_V2
        } else if self.raw_dps.contains_key("1") {
            &DEFAULT_DPS_V1
        } else {
            &[]
        };
        defaults.iter().map(|(dp, code)| (dp.to_string(), code.to_string())).collect()
    }

    /// Los DPs crudos traducidos a code (`switch_led`, `bright_value_v2`…).
    fn state(&self) -> Map<String, Value> {
        let map = self.dp_map();
        let mut out = Map::new();
        for (dp, v) in &self.raw_dps {
            out.insert(map.get(dp).cloned().unwrap_or_else(|| dp.clone()), v.clone());
        }
        js::js_order_object(&mut out);
        out
    }

    fn snapshot(&self) -> LightSnapshot {
        LightSnapshot {
            id: self.cfg.id.clone(),
            name: self.cfg.name.clone(),
            ip: self.ip.clone(),
            version: self.cfg.version.clone(),
            online: self.online,
            has_key: !self.cfg.key.is_empty(),
            product_id: self.cfg.product_id.clone(),
            category: self.cfg.category.clone(),
            dps: self.dp_map(),
            functions: self.cfg.functions.clone(),
            state: self.state(),
            raw_dps: self.raw_dps.clone(),
        }
    }

    fn live_session(&self) -> Option<mpsc::UnboundedSender<Command>> {
        self.session.clone().filter(|_| self.online)
    }

    /// Actualiza `power` con el estado actual; `true` si la luz se acaba de prender.
    fn note_power(&mut self) -> bool {
        let state = self.state();
        let Some(on) = js::nullish(state.get("switch_led")).or_else(|| js::nullish(state.get("switch"))).map(js::truthy) else {
            return false;
        };
        let turned_on = on && self.power != Some(true);
        self.power = Some(on);
        turned_on
    }
}

pub struct Light {
    pub id: String,
    hub: Hub,
    /// Avisa (con el id) cada vez que la luz pasa a estar prendida.
    power_on: broadcast::Sender<String>,
    state: Mutex<LightState>,
    /// Despierta al supervisor: la descubrió el broadcast o cambió de IP.
    kick: Notify,
    /// Cada set nuevo invalida los fundidos en curso.
    fade_token: AtomicU64,
    supervisor: Mutex<Option<JoinHandle<()>>>,
}

struct Fade {
    code: String,
    from: f64,
    to: f64,
}

struct ColourFade {
    code: String,
    from: Hsv,
    to: Hsv,
}

impl Light {
    fn new(cfg: DeviceConfig, ip: Option<String>, port: u16, hub: Hub, power_on: broadcast::Sender<String>) -> Arc<Self> {
        Arc::new(Self {
            id: cfg.id.clone(),
            hub,
            power_on,
            state: Mutex::new(LightState {
                cfg,
                ip,
                port,
                online: false,
                raw_dps: Map::new(),
                phase: Phase::Idle,
                stopped: false,
                fail_count: 0,
                backoff: RECONNECT,
                session: None,
                power: None,
                last_attempt: None,
            }),
            kick: Notify::new(),
            fade_token: AtomicU64::new(0),
            supervisor: Mutex::new(None),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LightState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> LightSnapshot {
        self.lock().snapshot()
    }

    pub fn is_online(&self) -> bool {
        self.lock().online
    }

    pub fn name(&self) -> String {
        self.lock().cfg.name.clone()
    }

    pub fn dp_map(&self) -> IndexMap<String, String> {
        self.lock().dp_map()
    }

    pub fn state(&self) -> Map<String, Value> {
        self.lock().state()
    }

    pub fn functions(&self) -> IndexMap<String, FunctionSpec> {
        self.lock().cfg.functions.clone()
    }

    /// Rango de un DP según la especificación que bajó la nube, con respaldo razonable.
    pub fn range(&self, code: &str, fallback: (f64, f64)) -> (f64, f64) {
        let spec = self.lock().cfg.functions.get(code).and_then(|f| serde_json::from_str::<Value>(&f.values).ok());
        match spec.as_ref().map(|v| (v.get("min").and_then(Value::as_f64), v.get("max").and_then(Value::as_f64))) {
            Some((Some(min), Some(max))) => (min, max),
            _ => fallback,
        }
    }

    pub fn rename(&self, name: &str) {
        self.lock().cfg.name = name.to_string();
        self.emit_change();
    }

    fn emit_change(&self) {
        self.hub.emit_with("state", || self.snapshot());
    }

    /// La descubrió el broadcast UDP: sólo puede anunciarse si está encendida y en la red.
    /// Si cambió de IP, reconectamos en la nueva; si estaba caída (p. ej. volvió la llave),
    /// retomamos ya sin esperar el backoff. Si ya está online/conectando, no hacemos nada.
    pub fn set_ip(&self, ip: &str) {
        let kick = {
            let mut st = self.lock();
            let changed = st.ip.as_deref() != Some(ip);
            st.ip = Some(ip.to_string());
            reconnect_now(st.phase, changed, st.last_attempt.map(|t| t.elapsed()))
        };
        if kick {
            self.kick.notify_one();
        }
    }

    fn start(self: &Arc<Self>) {
        let me = self.clone();
        *self.supervisor.lock().unwrap() = Some(tokio::spawn(async move { me.supervise().await }));
    }

    pub fn stop(&self) {
        {
            let mut st = self.lock();
            st.stopped = true;
            st.online = false;
            st.session = None;
        }
        if let Some(task) = self.supervisor.lock().unwrap().take() {
            task.abort(); // suelta la conexión y cierra el socket
        }
    }

    /// Mantiene la conexión: conecta, atiende la sesión y reintenta con backoff.
    async fn supervise(self: Arc<Self>) {
        loop {
            let opts = loop {
                let kicked = self.kick.notified();
                {
                    let mut st = self.lock();
                    if st.stopped {
                        return;
                    }
                    if let (Some(ip), false) = (st.ip.clone(), st.cfg.key.is_empty()) {
                        st.phase = Phase::Connecting;
                        st.last_attempt = Some(tokio::time::Instant::now());
                        break DeviceOptions {
                            id: st.cfg.id.clone(),
                            key: st.cfg.key.clone(),
                            ip,
                            version: st.cfg.version.clone(),
                            port: st.port,
                        };
                    }
                    st.phase = Phase::Idle;
                }
                kicked.await;
            };

            let attempt = tokio::select! {
                r = timeout(CONNECT_TIMEOUT, Session::connect(&opts)) => Some(r),
                _ = self.ip_changed(&opts.ip) => None,
            };
            let session = match attempt {
                None => {
                    self.reset_backoff();
                    continue;
                }
                Some(Ok(Ok(session))) => session,
                Some(Ok(Err(e))) => {
                    self.connect_failed(&e.to_string());
                    self.wait_backoff().await;
                    continue;
                }
                Some(Err(_)) => {
                    self.connect_failed("timeout en handshake (¿local key incorrecta?)");
                    self.wait_backoff().await;
                    continue;
                }
            };

            let (tx, rx) = mpsc::unbounded_channel();
            self.connected(&opts.ip, tx);
            let me = self.clone();
            let ended = tokio::select! {
                r = session.run(rx, move |event| me.on_session_event(event)) => Some(r),
                _ = self.ip_changed(&opts.ip) => None,
            };
            match ended {
                // Cambió de IP: se reconecta ya en la nueva.
                None => {
                    self.disconnected(None);
                    self.reset_backoff();
                }
                Some(result) => {
                    self.disconnected(Some(result.err().map_or_else(|| "sesión cerrada".into(), |e| e.to_string())));
                    self.wait_backoff().await;
                }
            }
        }
    }

    /// Termina cuando la IP deja de ser `ip`.
    async fn ip_changed(&self, ip: &str) {
        loop {
            let kicked = self.kick.notified();
            if self.lock().ip.as_deref() != Some(ip) {
                return;
            }
            kicked.await;
        }
    }

    fn reset_backoff(&self) {
        self.lock().backoff = RECONNECT;
    }

    async fn wait_backoff(&self) {
        let delay = {
            let mut st = self.lock();
            st.phase = Phase::Backoff;
            let delay = st.backoff;
            st.backoff = (delay * 2).min(RECONNECT_MAX);
            delay
        };
        tokio::select! {
            _ = sleep(delay) => {}
            _ = self.kick.notified() => self.reset_backoff(),
        }
    }

    fn connected(&self, ip: &str, tx: mpsc::UnboundedSender<Command>) {
        let name = {
            let mut st = self.lock();
            if st.stopped {
                return; // la soltaron mientras terminaba el handshake
            }
            st.online = true;
            st.fail_count = 0;
            st.backoff = RECONNECT;
            st.session = Some(tx);
            st.phase = Phase::Connected;
            st.cfg.name.clone()
        };
        log(format!("{name}: conectada ({ip})"));
        self.emit_change();
    }

    /// Primer fallo: un aviso y listo. Después reintenta en segundo plano, en silencio y
    /// cada vez más espaciado (backoff), para no inundar la terminal cuando la lámpara está
    /// apagada de la llave. Vuelve a hablar recién cuando conecta.
    fn connect_failed(&self, msg: &str) {
        let (first, name) = {
            let mut st = self.lock();
            let first = st.fail_count == 0;
            st.fail_count += 1;
            (first, st.cfg.name.clone())
        };
        if first {
            log(format!("{name}: no conecta, reintentando en segundo plano ({msg})"));
        }
    }

    fn disconnected(&self, reason: Option<String>) {
        let name = {
            let mut st = self.lock();
            st.online = false;
            st.session = None;
            st.power = None;
            st.cfg.name.clone()
        };
        if let Some(reason) = reason {
            log(format!("{name}: desconectada ({reason})"));
        }
        self.emit_change();
    }

    fn on_session_event(&self, event: Event) {
        match event {
            Event::Dps(dps) => {
                let turned_on = {
                    let mut st = self.lock();
                    st.raw_dps.extend(dps);
                    js::js_order_object(&mut st.raw_dps);
                    st.note_power()
                };
                self.emit_change();
                self.announce_power(turned_on);
            }
            // Un error con la lámpara conectada (los de un connect fallido ya se resumen arriba).
            Event::Error(msg) => {
                let st = self.lock();
                if st.online {
                    log(format!("{}: error {msg}", st.cfg.name));
                }
            }
        }
    }

    /// Re-lee los DPs. El estado llega igual por los eventos; el timeout evita quedar colgado.
    pub async fn refresh(&self) -> SetResult {
        let tx = self.lock().live_session().ok_or("offline")?;
        let (done, wait) = oneshot::channel();
        tx.send(Command::Query(done)).map_err(|_| "offline")?;
        let _ = timeout(REFRESH_TIMEOUT, wait).await;
        self.emit_change();
        Ok(())
    }

    /// Encola valores por code (o dpId directo si no hay mapeo). El orden de los envíos es el
    /// orden de las llamadas.
    fn enqueue(st: &mut LightState, values: &Map<String, Value>) -> Result<bool, String> {
        let tx = st.live_session().ok_or("offline")?;
        let code_to_dp: HashMap<String, String> = st.dp_map().into_iter().map(|(dp, code)| (code, dp)).collect();
        let mut data = Map::new();
        for (k, v) in js::entries(values) {
            data.insert(code_to_dp.get(k).cloned().unwrap_or_else(|| k.clone()), v.clone());
        }
        // Ordenados por número de DP, como los mandaba Node: el foco toma el último DP del
        // paquete como modo.
        js::js_order_object(&mut data);
        let mut wire = Value::Object(data.clone());
        js::normalize(&mut wire);
        let Value::Object(wire) = wire else { unreachable!() };
        tx.send(Command::Set(wire)).map_err(|_| "offline")?;
        st.raw_dps.extend(data);
        js::js_order_object(&mut st.raw_dps);
        Ok(st.note_power())
    }

    fn send(&self, values: &Map<String, Value>) -> SetResult {
        let turned_on = Self::enqueue(&mut self.lock(), values)?;
        self.emit_change();
        self.announce_power(turned_on);
        Ok(())
    }

    fn announce_power(&self, turned_on: bool) {
        if turned_on {
            let _ = self.power_on.send(self.id.clone());
        }
    }

    /// Espera a que todo lo encolado salga por el socket (para cerrar sin perder órdenes).
    pub async fn flush(&self) {
        let Some(tx) = self.lock().live_session() else { return };
        let (done, wait) = oneshot::channel();
        if tx.send(Command::Flush(done)).is_ok() {
            let _ = timeout(FLUSH_TIMEOUT, wait).await;
        }
    }

    /// Un paso de fundido: sólo sale si nadie mandó otra cosa mientras tanto. El chequeo y el
    /// envío van bajo el mismo lock que `set` usa para invalidar, así no se cuela un paso viejo.
    fn send_step(&self, token: u64, values: &Map<String, Value>) -> Result<bool, String> {
        {
            let mut st = self.lock();
            if self.fade_token.load(Ordering::SeqCst) != token || !st.online {
                return Ok(false);
            }
            Self::enqueue(&mut st, values)?;
        }
        self.emit_change();
        Ok(true)
    }

    /// Corta el fundido que esté en curso (los pasos que faltan ya no salen). Bajo el mismo lock
    /// que `send_step`, para que no se cuele uno.
    pub fn cancel_fade(&self) {
        let _st = self.lock();
        self.fade_token.fetch_add(1, Ordering::SeqCst);
    }

    /// `values`: { code -> value } (o dpId directo si no hay mapeo).
    /// `transition_ms > 0`: brillo/temperatura/color se interpolan en pasos desde el estado actual.
    ///
    /// Lo inmediato se encola antes de devolver el future; el future corre el fundido.
    pub fn set(self: &Arc<Self>, values: &Map<String, Value>, transition_ms: f64) -> BoxFuture<'static, SetResult> {
        let (token, immediate, fades, colour_fades) = {
            let st = self.lock();
            if st.live_session().is_none() {
                return ready(Err("offline".to_string())).boxed();
            }
            let token = self.fade_token.fetch_add(1, Ordering::SeqCst) + 1;
            let state = st.state();
            let can_fade = transition_ms >= 2.0 * FADE_STEP_MS && is_on(&state, true);
            let mut immediate = Map::new();
            let mut fades = Vec::new();
            let mut colour_fades = Vec::new();
            for (code, v) in js::entries(values) {
                let cur = state.get(code.as_str());
                let number = |x: Option<&Value>| x.and_then(Value::as_f64);
                if can_fade
                    && FADE_CODES.contains(&code.as_str())
                    && v.is_number()
                    && cur.is_some_and(Value::is_number)
                    && number(cur) != number(Some(v))
                {
                    fades.push(Fade { code: code.clone(), from: number(cur).unwrap_or(0.0), to: number(Some(v)).unwrap_or(0.0) });
                } else if can_fade && COLOUR_CODES.contains(&code.as_str()) && v.is_string() && cur.is_some_and(Value::is_string) {
                    let version = ColourVersion::of_code(code);
                    let in_colour = state.get("work_mode").and_then(Value::as_str) == Some("colour");
                    match (cur.and_then(|c| decode_colour(version, c)), decode_colour(version, v)) {
                        (Some(from), Some(to)) if in_colour => colour_fades.push(ColourFade { code: code.clone(), from, to }),
                        _ => {
                            immediate.insert(code.clone(), v.clone());
                        }
                    }
                } else {
                    immediate.insert(code.clone(), v.clone());
                }
            }
            (token, immediate, fades, colour_fades)
        };
        if !immediate.is_empty()
            && let Err(e) = self.send(&immediate)
        {
            return ready(Err(e)).boxed();
        }
        if fades.is_empty() && colour_fades.is_empty() {
            return ready(Ok(())).boxed();
        }

        let steps = js::round(transition_ms / FADE_STEP_MS).clamp(2.0, FADE_MAX_STEPS);
        let step_ms = transition_ms / steps;
        let me = self.clone();
        async move {
            let steps = steps as u32;
            for i in 1..=steps {
                let t = f64::from(i) / f64::from(steps);
                let mut frame = Map::new();
                for f in &fades {
                    frame.insert(f.code.clone(), Value::from(js::round(f.from + (f.to - f.from) * t) as i64));
                }
                for c in &colour_fades {
                    frame.insert(c.code.clone(), Value::from(encode_colour(ColourVersion::of_code(&c.code), lerp_hsv(c.from, c.to, t))));
                }
                if !me.send_step(token, &frame)? {
                    return Ok(());
                }
                if i < steps {
                    sleep(Duration::from_secs_f64(step_ms.max(0.0) / 1000.0)).await;
                }
            }
            Ok(())
        }
        .boxed()
    }
}

pub struct LightManager {
    lights: RwLock<IndexMap<String, Arc<Light>>>,
    pub discovery: Arc<Discovery>,
    hub: Hub,
    port: u16,
    power_on: broadcast::Sender<String>,
}

impl LightManager {
    pub fn new(configs: Vec<DeviceConfig>, hub: Hub) -> Arc<Self> {
        Self::with_port(configs, hub, device::PORT)
    }

    pub(crate) fn with_port(configs: Vec<DeviceConfig>, hub: Hub, port: u16) -> Arc<Self> {
        let manager = Arc::new_cyclic(|me: &Weak<LightManager>| {
            let me = me.clone();
            let discovery = Discovery::new(
                move |found, announce| {
                    if let Some(manager) = me.upgrade() {
                        manager.on_discovered(found, announce);
                    }
                },
                log,
            );
            LightManager { lights: RwLock::new(IndexMap::new()), discovery, hub, port, power_on: broadcast::channel(64).0 }
        });
        manager.load(configs);
        manager
    }

    pub fn start(&self) {
        self.discovery.start();
    }

    /// Cada anuncio UDP de un foco. Si estaba caído (p. ej. apagado de la llave) se reconecta
    /// ya, sin esperar el backoff; `announce` es si hay algo nuevo para mostrar en el front.
    fn on_discovered(&self, found: Found, announce: bool) {
        if let Some(light) = self.get(&found.id) {
            light.set_ip(&found.ip);
            let changed = {
                let mut st = light.lock();
                let changed = st.cfg.ip.as_deref() != Some(found.ip.as_str());
                st.cfg.ip = Some(found.ip.clone());
                changed
            };
            // Última IP conocida como respaldo si en alguna red no llegan los broadcasts UDP.
            if changed {
                config::remember_ip(&found.id, &found.ip);
            }
        }
        if announce {
            self.hub.emit_with("discovery", || self.discovery.found());
        }
    }

    /// Ids de las luces que se van prendiendo (por la app, la tecla, la web o al reconectar).
    pub fn subscribe_power_on(&self) -> broadcast::Receiver<String> {
        self.power_on.subscribe()
    }

    /// Espera a que salga todo lo encolado en todas las luces.
    pub async fn flush_all(&self) {
        futures::future::join_all(self.all().iter().map(|l| l.flush())).await;
    }

    /// Reemplaza todas las luces (después del setup).
    pub fn load(&self, configs: Vec<DeviceConfig>) {
        let mut lights = self.lights.write().unwrap();
        for light in lights.values() {
            light.stop();
        }
        lights.clear();
        for cfg in configs {
            let ip = self.discovery.get(&cfg.id).map(|f| f.ip).or_else(|| cfg.ip.clone());
            let light = Light::new(cfg, ip, self.port, self.hub.clone(), self.power_on.clone());
            light.start();
            if let Some(prev) = lights.insert(light.id.clone(), light) {
                prev.stop();
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<Arc<Light>> {
        self.lights.read().unwrap().get(id).cloned()
    }

    pub fn all(&self) -> Vec<Arc<Light>> {
        self.lights.read().unwrap().values().cloned().collect()
    }

    pub fn snapshots(&self) -> Vec<LightSnapshot> {
        self.all().iter().map(|l| l.snapshot()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuya::fake::{FakeBulb, KEY};
    use serde_json::json;

    pub(crate) fn config() -> DeviceConfig {
        let mut cfg = DeviceConfig {
            id: "devid123".into(),
            name: "luz test".into(),
            key: String::from_utf8(KEY.to_vec()).unwrap(),
            version: "3.5".into(),
            ..Default::default()
        };
        for (dp, code) in DEFAULT_DPS_V2 {
            cfg.dps.insert(dp.into(), code.into());
        }
        cfg
    }

    async fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
        for _ in 0..300 {
            if cond() {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("no pasó: {what}");
    }

    struct Online {
        light: Arc<Light>,
        bulb: FakeBulb,
        power: broadcast::Receiver<String>,
    }

    async fn online_light_with(initial: &str) -> Online {
        let bulb = FakeBulb::with(*KEY, initial).await;
        let (power_tx, power) = broadcast::channel(16);
        let light = Light::new(config(), Some("127.0.0.1".into()), bulb.port, Hub::new(), power_tx);
        light.start();
        wait_until("conectar al foco de mentira", || light.is_online() && light.state().contains_key("bright_value_v2")).await;
        Online { light, bulb, power }
    }

    async fn online_light() -> Online {
        online_light_with(crate::tuya::fake::INITIAL_STATE).await
    }

    fn values(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[tokio::test]
    async fn conecta_y_traduce_los_dps_a_codes() {
        let Online { light, .. } = online_light().await;
        let snap = light.snapshot();
        assert!(snap.online && snap.has_key);
        assert_eq!(snap.state["switch_led"], json!(true));
        assert_eq!(snap.state["bright_value_v2"], json!(500));
        assert_eq!(snap.raw_dps["22"], json!(500));
        light.stop();
        assert!(!light.is_online());
    }

    #[tokio::test]
    async fn manda_los_dps_ordenados_por_numero() {
        let Online { light, mut bulb, .. } = online_light().await;
        // En el orden del pedido el modo quedaría al final; el foco lo tiene que recibir ordenado.
        let v = values(json!({ "colour_data_v2": "00f003e803e8", "work_mode": "colour", "switch_led": true }));
        light.set(&v, 0.0).await.unwrap();
        let sent = bulb.sets.recv().await.unwrap();
        let keys: Vec<String> = sent["data"]["dps"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["20", "21", "24"]);
        assert_eq!(light.state()["work_mode"], json!("colour"));
    }

    #[tokio::test]
    async fn funde_el_brillo_en_pasos_hasta_el_valor_pedido() {
        let Online { light, mut bulb, .. } = online_light().await;
        light.set(&values(json!({ "bright_value_v2": 1000 })), 360.0).await.unwrap();
        let mut seen = Vec::new();
        while let Ok(Some(set)) = timeout(Duration::from_millis(300), bulb.sets.recv()).await {
            seen.push(set["data"]["dps"]["22"].as_i64().unwrap());
        }
        assert_eq!(seen, [625, 750, 875, 1000]); // 360 ms / 90 ms = 4 pasos, desde 500
    }

    #[tokio::test]
    async fn un_set_nuevo_corta_el_fundido_anterior() {
        let Online { light, mut bulb, .. } = online_light().await;
        let fade = tokio::spawn(light.set(&values(json!({ "bright_value_v2": 1000 })), 2700.0));
        sleep(Duration::from_millis(150)).await;
        light.set(&values(json!({ "bright_value_v2": 10 })), 0.0).await.unwrap();
        fade.await.unwrap().unwrap();
        let mut last = None;
        while let Ok(Some(set)) = timeout(Duration::from_millis(300), bulb.sets.recv()).await {
            last = set["data"]["dps"]["22"].as_i64();
        }
        assert_eq!(last, Some(10));
    }

    #[tokio::test]
    async fn sin_conexion_responde_offline() {
        let light = Light::new(config(), None, 1, Hub::new(), broadcast::channel(1).0);
        assert_eq!(light.set(&values(json!({ "switch_led": true })), 0.0).await, Err("offline".into()));
        assert_eq!(light.refresh().await, Err("offline".into()));
        light.flush().await; // sin sesión no espera nada
    }

    #[tokio::test]
    async fn avisa_cuando_una_luz_se_prende_por_donde_sea() {
        // Conecta apagada: no hay aviso.
        let Online { light, bulb, mut power } = online_light_with(r#"{"20":false,"21":"white","22":500,"23":0}"#).await;
        assert!(power.try_recv().is_err());
        // Alguien la prende con la tecla o la app: el foco lo reporta y hay aviso.
        let mut on = Map::new();
        on.insert("20".into(), json!(true));
        bulb.push.send(on).unwrap();
        assert_eq!(timeout(Duration::from_secs(2), power.recv()).await.unwrap().unwrap(), "devid123");
        // Que la apaguen no avisa (se espera a que el foco confirme)...
        light.set(&values(json!({ "switch_led": false })), 0.0).await.unwrap();
        light.flush().await;
        sleep(Duration::from_millis(100)).await;
        assert!(power.try_recv().is_err());
        // ...que la prendan desde acá, sí, y el eco del foco no repite el aviso.
        light.set(&values(json!({ "switch_led": true })), 0.0).await.unwrap();
        assert_eq!(timeout(Duration::from_secs(2), power.recv()).await.unwrap().unwrap(), "devid123");
        light.flush().await;
        sleep(Duration::from_millis(100)).await;
        assert!(power.try_recv().is_err());
    }

    #[tokio::test]
    async fn al_conectar_prendida_tambien_avisa() {
        let Online { mut power, .. } = online_light().await;
        assert_eq!(power.try_recv().unwrap(), "devid123");
    }

    #[test]
    fn un_anuncio_reconecta_ya_salvo_que_este_conectada_o_recien_lo_haya_intentado() {
        let s = Duration::from_secs;
        assert!(reconnect_now(Phase::Idle, false, None));
        assert!(reconnect_now(Phase::Backoff, false, Some(s(25)))); // volvió la llave: no espera el backoff
        assert!(!reconnect_now(Phase::Backoff, false, Some(s(3)))); // recién intentó: espera
        assert!(reconnect_now(Phase::Backoff, true, Some(s(3)))); // cambió de IP: ya
        assert!(!reconnect_now(Phase::Connected, false, None));
        assert!(!reconnect_now(Phase::Connecting, false, None));
        assert!(reconnect_now(Phase::Connected, true, None));
    }

    #[test]
    fn sin_mapeo_usa_los_dps_por_defecto_segun_lo_que_reporta() {
        let light = Light::new(DeviceConfig { id: "x".into(), ..Default::default() }, None, 1, Hub::new(), broadcast::channel(1).0);
        assert!(light.dp_map().is_empty());
        light.lock().raw_dps.insert("20".into(), json!(true));
        assert_eq!(light.dp_map()["24"], "colour_data_v2");
        assert_eq!(light.state()["switch_led"], json!(true));
    }
}
