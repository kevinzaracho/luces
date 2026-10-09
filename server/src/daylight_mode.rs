//! Modo luz natural: cada tanto calcula cómo está la luz afuera y la copia en las lámparas.

use crate::config;
use crate::hub::{Hub, log};
use crate::js;
use crate::lights::{Light, LightManager, is_on};
use crate::model::colour::{ColourVersion, encode_colour};
use crate::model::daylight::{
    DaylightConfig, LampMode, LightTarget, NightBehaviour, SkyLight, cloud_from_radiation, default_daylight, evaluate, phase_label,
    radiation_confidence,
};
use crate::model::solar::{SunTimes, solar_position, sun_times};
use crate::weather::{Place, WeatherCache, WeatherSnapshot, cloud_at, shortwave_at};
use futures::FutureExt;
use futures::future::join_all;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

const MIN_INTERVAL_S: f64 = 20.0;
const MAX_INTERVAL_S: f64 = 900.0;
/// Umbrales para no repetir órdenes que no cambian nada (evita parpadeos y tráfico).
const CCT_EPSILON_K: f64 = 20.0;
const BRIGHT_EPSILON_PCT: f64 = 0.8;
/// Fundido corto para una luz que alguien acaba de prender: llega al color del cielo enseguida.
const ADOPT_TRANSITION_MS: f64 = 1500.0;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct SkyStatus {
    #[serde(flatten)]
    pub sky: SkyLight,
    pub azimuth: f64,
    pub at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CloudSource {
    #[serde(rename = "radiacion")]
    Radiacion,
    #[serde(rename = "pronostico")]
    Pronostico,
    #[serde(rename = "sin datos")]
    SinDatos,
}

/// Nubosidad efectiva usada (0-1) y de dónde salió.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Cloud {
    pub value: f64,
    pub source: CloudSource,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaylightStatus {
    pub running: bool,
    pub config: DaylightConfig,
    pub sky: Option<SkyStatus>,
    pub target: Option<LightTarget>,
    pub sun: SunTimes,
    pub weather: Option<Arc<WeatherSnapshot>>,
    pub weather_error: Option<String>,
    pub cloud: Option<Cloud>,
    pub phase_label: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PreviewPoint {
    pub at: f64,
    pub cct: f64,
    pub brightness: f64,
    pub elevation: f64,
    pub illuminance: f64,
    pub on: bool,
}

#[derive(Clone, Copy, Debug)]
struct Sent {
    on: bool,
    mode: LampMode,
    cct: f64,
    brightness: f64,
}

impl Sent {
    fn of(target: &LightTarget) -> Self {
        Self { on: target.on, mode: target.mode, cct: target.rendered_cct, brightness: target.brightness }
    }
}

pub fn sanitize_daylight(input: &Value, base: &DaylightConfig) -> DaylightConfig {
    let mut c = match js::to_value(base) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    if let Value::Object(input) = input {
        c.extend(input.clone());
    }
    let d = default_daylight();
    let num = |k: &str, lo: f64, hi: f64, fallback: f64| js::finite_number(c.get(k)).map_or(fallback, |v| v.max(lo).min(hi));
    let text = |k: &str, fallback: &str, max: usize| {
        js::nullish(c.get(k)).map_or_else(|| fallback.to_string(), js::string).chars().take(max).collect::<String>()
    };
    let min_brightness = num("minBrightness", 1.0, 100.0, d.min_brightness);
    DaylightConfig {
        version: d.version,
        latitude: num("latitude", -90.0, 90.0, d.latitude),
        longitude: num("longitude", -180.0, 180.0, d.longitude),
        place_name: text("placeName", &d.place_name, 120),
        timezone: text("timezone", &d.timezone, 80),
        direct_weight: num("directWeight", 0.0, 1.0, d.direct_weight),
        use_clouds: js::truthy_opt(c.get("useClouds")),
        heavy_clouds: js::truthy_opt(c.get("heavyClouds")),
        extended_colour: js::truthy_opt(c.get("extendedColour")),
        min_brightness,
        max_brightness: num("maxBrightness", min_brightness, 100.0, d.max_brightness),
        lux_min: num("luxMin", 0.1, 1000.0, d.lux_min),
        lux_max: num("luxMax", 100.0, 120_000.0, d.lux_max),
        night_behaviour: match c.get("nightBehaviour").and_then(Value::as_str) {
            Some("apagar") => NightBehaviour::Apagar,
            Some("fiel") => NightBehaviour::Fiel,
            _ => NightBehaviour::Calido,
        },
        night_cct: num("nightCct", 1700.0, 6500.0, d.night_cct),
        night_brightness: num("nightBrightness", 1.0, 100.0, d.night_brightness),
        night_lux: num("nightLux", 0.01, 500.0, d.night_lux),
        white_min_k: num("whiteMinK", 1800.0, 4000.0, d.white_min_k),
        white_max_k: num("whiteMaxK", 4500.0, 9000.0, d.white_max_k),
        interval_sec: num("intervalSec", MIN_INTERVAL_S, MAX_INTERVAL_S, d.interval_sec),
        transition_ms: num("transitionMs", 0.0, 60_000.0, d.transition_ms),
    }
}

/// Nubosidad efectiva: la radiación pronosticada es mejor señal que el % de nubes.
fn cloud_now(snap: Option<&WeatherSnapshot>, at: f64, elevation: f64) -> Cloud {
    let Some(snap) = snap else { return Cloud { value: 0.0, source: CloudSource::SinDatos } };
    let forecast = cloud_at(snap, at).unwrap_or(snap.current.cloud_cover / 100.0);
    let Some(from_radiation) = shortwave_at(snap, at).and_then(|sw| cloud_from_radiation(sw, elevation)) else {
        return Cloud { value: forecast, source: CloudSource::Pronostico };
    };
    let confidence = radiation_confidence(elevation);
    Cloud {
        value: confidence * from_radiation + (1.0 - confidence) * forecast,
        source: if confidence > 0.5 { CloudSource::Radiacion } else { CloudSource::Pronostico },
    }
}

struct DaylightState {
    running: bool,
    config: DaylightConfig,
    weather_error: Option<String>,
    timer: Option<JoinHandle<()>>,
    sent: HashMap<String, Sent>,
    /// Luces que apagó alguien más (Google Home, la app, la tecla): no se vuelven a prender solas.
    externally_off: HashSet<String>,
    /// Luces que está fundiendo un horario (prender o apagar de a poco): el modo no las toca
    /// hasta que termine. Es un contador: dos horarios sobre la misma luz se pisan sin soltarla.
    held: HashMap<String, u32>,
    last_sky: Option<SkyStatus>,
    last_target: Option<LightTarget>,
    last_cloud: Option<Cloud>,
}

pub struct Daylight {
    manager: Arc<LightManager>,
    hub: Hub,
    weather: WeatherCache,
    state: Mutex<DaylightState>,
}

enum Decision {
    LeaveAlone,
    ExternallyOff,
    Proceed { resumed: bool, changed: bool },
}

impl Daylight {
    pub const NAME: &'static str = "luz natural";

    pub fn new(manager: Arc<LightManager>, hub: Hub) -> Arc<Self> {
        let mut turned_on = manager.subscribe_power_on();
        let daylight = Arc::new(Self {
            manager,
            hub,
            weather: WeatherCache::new(),
            state: Mutex::new(DaylightState {
                running: false,
                config: config::load_daylight(),
                weather_error: None,
                timer: None,
                sent: HashMap::new(),
                externally_off: HashSet::new(),
                held: HashMap::new(),
                last_sky: None,
                last_target: None,
                last_cloud: None,
            }),
        });
        // Una luz que alguien prende (la app, la tecla, la web) toma el color del cielo al toque,
        // sin esperar a la próxima vuelta.
        let me = Arc::downgrade(&daylight);
        tokio::spawn(async move {
            loop {
                match turned_on.recv().await {
                    Ok(id) => match me.upgrade() {
                        Some(daylight) => daylight.light_turned_on(&id),
                        None => return,
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        daylight
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DaylightState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn running(&self) -> bool {
        self.lock().running
    }

    pub fn config(&self) -> DaylightConfig {
        self.lock().config.clone()
    }

    fn place(&self) -> Place {
        let c = self.config();
        Place { name: c.place_name, latitude: c.latitude, longitude: c.longitude, timezone: c.timezone, country: None, admin1: None }
    }

    pub fn status(&self) -> DaylightStatus {
        let (running, config, sky, target, weather_error, cloud) = {
            let st = self.lock();
            (st.running, st.config.clone(), st.last_sky, st.last_target, st.weather_error.clone(), st.last_cloud)
        };
        DaylightStatus {
            sun: sun_times(js::now_ms(), config.latitude, config.longitude),
            weather: self.weather.cached(),
            phase_label: sky.map(|s| phase_label(s.sky.phase)),
            running,
            config,
            sky,
            target,
            weather_error,
            cloud,
        }
    }

    fn emit_change(&self) {
        self.hub.emit_with("daylight", || self.status());
    }

    pub async fn refresh_weather(&self, force: bool) -> Option<Arc<WeatherSnapshot>> {
        let snap = self.weather.get(&self.place(), force).await;
        self.lock().weather_error = self.weather.last_error();
        snap
    }

    pub fn update(self: &Arc<Self>, input: &Value) -> DaylightConfig {
        let (config, moved, running) = {
            let mut st = self.lock();
            let before = st.config.clone();
            st.config = sanitize_daylight(input, &st.config);
            config::save_daylight(&st.config);
            st.sent.clear(); // que el próximo tick reafirme todo
            let moved = before.latitude != st.config.latitude || before.longitude != st.config.longitude;
            (st.config.clone(), moved, st.running)
        };
        if moved {
            self.weather.invalidate();
            let me = self.clone();
            tokio::spawn(async move {
                me.refresh_weather(true).await;
                me.emit_change();
            });
        }
        self.emit_change();
        if running {
            self.reschedule();
        }
        config
    }

    pub fn start(self: &Arc<Self>, input: Option<&Value>) {
        if let Some(input) = input.filter(|v| js::truthy(v)) {
            self.update(input);
        }
        let place = {
            let mut st = self.lock();
            if st.running {
                return;
            }
            st.running = true;
            st.sent.clear();
            st.externally_off.clear();
            // El modo ajusta las luces que están prendidas; no prende la casa entera. Una luz
            // apagada se suma sola en cuanto alguien la prende (y toma el color al instante).
            for light in self.manager.all() {
                if light.is_online() && !is_on(&light.state(), false) {
                    st.externally_off.insert(light.id.clone());
                }
            }
            st.config.place_name.clone()
        };
        config::save_modes(&config::Modes { daylight: true });
        self.emit_change();
        log(format!("luz natural: sigue el sol en {place}"));
        self.spawn_tick();
    }

    pub fn stop(&self) {
        {
            let mut st = self.lock();
            if !st.running {
                return;
            }
            st.running = false;
            if let Some(task) = st.timer.take() {
                task.abort();
            }
            st.sent.clear();
            st.externally_off.clear();
            // Que al volver a arrancar nadie use el objetivo de la última vez (puede ser de
            // hace horas): hasta la primera vuelta no hay objetivo.
            st.last_target = None;
        }
        config::save_modes(&config::Modes { daylight: false });
        self.emit_change();
        log("luz natural: apagada");
    }

    fn spawn_tick(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move { me.tick().await });
    }

    fn reschedule(self: &Arc<Self>) {
        let mut st = self.lock();
        if let Some(task) = st.timer.take() {
            task.abort();
        }
        if !st.running {
            return;
        }
        let delay = Duration::from_secs_f64(st.config.interval_sec.max(0.0));
        let me = self.clone();
        st.timer = Some(tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            // La vuelta corre aparte: si la reprograman mientras tanto, no se corta a la mitad.
            me.spawn_tick();
        }));
    }

    async fn tick(self: &Arc<Self>) {
        if !self.running() {
            return;
        }
        let round = std::panic::AssertUnwindSafe(async {
            let snap = self.refresh_weather(false).await;
            // Pedir el clima puede tardar: si mientras tanto pararon el modo, no se toca nada.
            if !self.running() {
                return;
            }
            let cfg = self.config();
            // Se apunta a dónde va a estar el sol a mitad del fundido, no a dónde está ahora.
            let at = js::now_ms() + cfg.transition_ms / 2.0;
            let pos = solar_position(at, cfg.latitude, cfg.longitude);
            let cloud = cloud_now(snap.as_deref(), at, pos.elevation);
            let (sky, target) = evaluate(pos.elevation, cloud.value, &cfg);
            {
                let mut st = self.lock();
                st.last_sky = Some(SkyStatus { sky, azimuth: pos.azimuth, at });
                st.last_target = Some(target);
                st.last_cloud = Some(cloud);
            }
            self.apply(&target, &cfg).await;
            self.emit_change();
        });
        if round.catch_unwind().await.is_err() {
            log("luz natural: error calculando la luz, sigo en la próxima vuelta");
        }
        self.reschedule();
    }

    async fn apply(&self, target: &LightTarget, cfg: &DaylightConfig) {
        let mut jobs = Vec::new();
        for light in self.manager.all().into_iter().filter(|l| l.is_online()) {
            let id = light.id.clone();
            let on = is_on(&light.state(), false);
            let decision = {
                let mut st = self.lock();
                if st.held.contains_key(&id) {
                    continue;
                }
                let prev = st.sent.get(&id).copied();
                // Si la luz está apagada y no fui yo quien la apagó, la apagó alguien más: una
                // automatización de Google Home, la app o la tecla de la pared. No se vuelve a
                // prender sola; se retoma recién cuando alguien la prenda.
                if !on && prev.is_some_and(|p| p.on) {
                    st.externally_off.insert(id.clone());
                    st.sent.remove(&id);
                    Decision::ExternallyOff
                } else if !on && (prev.is_none() || st.externally_off.contains(&id)) {
                    // Apagada desde antes de que la tomara el modo (p. ej. conectó después de
                    // arrancarlo): tampoco se prende sola.
                    st.externally_off.insert(id.clone());
                    Decision::LeaveAlone
                } else {
                    let resumed = st.externally_off.remove(&id);
                    let changed = prev.is_none_or(|p| {
                        p.on != target.on
                            || p.mode != target.mode
                            || (p.cct - target.rendered_cct).abs() >= CCT_EPSILON_K
                            || (p.brightness - target.brightness).abs() >= BRIGHT_EPSILON_PCT
                    });
                    if changed {
                        st.sent.insert(id.clone(), Sent::of(target));
                    }
                    Decision::Proceed { resumed, changed }
                }
            };
            match decision {
                Decision::LeaveAlone => {}
                Decision::ExternallyOff => log(format!("luz natural: {} la apagaron por fuera, la dejo tranquila", light.name())),
                Decision::Proceed { resumed, changed } => {
                    if resumed {
                        log(format!("luz natural: {} volvió a prenderse, retomo", light.name()));
                    }
                    if changed {
                        let job = light.set(&self.values_for(&light, target, cfg), cfg.transition_ms);
                        let name = light.name();
                        jobs.push(async move {
                            if let Err(e) = job.await {
                                log(format!("luz natural {name}: {e}"));
                            }
                        });
                    }
                }
            }
        }
        join_all(jobs).await;
    }

    /// Alguien prendió una luz con el modo corriendo: se suma ya, con un fundido corto. Si el
    /// objetivo es tenerlas apagadas (noche con "apagar") se respeta que la prendieron a mano.
    fn light_turned_on(&self, id: &str) {
        let Some(light) = self.manager.get(id).filter(|l| l.is_online()) else { return };
        let (target, cfg, resumed) = {
            let mut st = self.lock();
            if !st.running || st.held.contains_key(id) {
                return;
            }
            let Some(target) = st.last_target.filter(|t| t.on) else { return };
            let resumed = st.externally_off.remove(id);
            st.sent.insert(id.to_string(), Sent::of(&target));
            (target, st.config.clone(), resumed)
        };
        if resumed {
            log(format!("luz natural: {} volvió a prenderse, retomo", light.name()));
        }
        let job = light.set(&self.values_for(&light, &target, &cfg), ADOPT_TRANSITION_MS);
        tokio::spawn(async move {
            if let Err(e) = job.await {
                log(format!("luz natural {}: {e}", light.name()));
            }
        });
    }

    /// Lo que la luz debería mostrar ahora según el cielo (`None` si el modo no corre o el
    /// objetivo es tenerlas apagadas).
    pub fn target_values(&self, light: &Light) -> Option<Map<String, Value>> {
        let (target, cfg) = {
            let st = self.lock();
            if !st.running {
                return None;
            }
            (st.last_target.filter(|t| t.on)?, st.config.clone())
        };
        Some(self.values_for(light, &target, &cfg))
    }

    /// Un horario toma la luz para fundirla: el modo no la toca hasta `release`.
    pub fn hold(&self, id: &str) {
        *self.lock().held.entry(id.to_string()).or_default() += 1;
    }

    pub fn release(&self, id: &str) {
        let mut st = self.lock();
        if let Some(n) = st.held.get_mut(id) {
            *n -= 1;
            if *n == 0 {
                st.held.remove(id);
            }
        }
    }

    /// Para los tests de otros módulos: el modo corriendo con un objetivo ya calculado, sin
    /// tocar `config/` ni salir a buscar el clima.
    #[cfg(test)]
    pub(crate) fn fake_running(&self, target: LightTarget) {
        let mut st = self.lock();
        st.running = true;
        st.config = default_daylight();
        st.last_target = Some(target);
    }

    fn values_for(&self, light: &Light, target: &LightTarget, cfg: &DaylightConfig) -> Map<String, Value> {
        let codes: HashSet<String> = light.dp_map().into_values().chain(light.state().into_iter().map(|(k, _)| k)).collect();
        let power = ["switch_led", "switch", "led_switch"].into_iter().find(|c| codes.contains(*c)).unwrap_or("switch_led");
        let mut values = Map::new();
        if !target.on {
            values.insert(power.into(), false.into());
            return values;
        }
        values.insert(power.into(), true.into());
        let v2 = codes.contains("bright_value_v2") || codes.contains("colour_data_v2");
        if let (LampMode::Colour, Some(hsv)) = (target.mode, target.hsv) {
            if codes.contains("work_mode") {
                values.insert("work_mode".into(), "colour".into());
            }
            let (code, version) = if v2 { ("colour_data_v2", ColourVersion::V2) } else { ("colour_data", ColourVersion::V1) };
            values.insert(code.into(), encode_colour(version, hsv).into());
            return values;
        }
        if codes.contains("work_mode") {
            values.insert("work_mode".into(), "white".into());
        }
        let (bright_code, temp_code) = if v2 { ("bright_value_v2", "temp_value_v2") } else { ("bright_value", "temp_value") };
        let (b_min, b_max) = light.range(bright_code, if v2 { (10.0, 1000.0) } else { (25.0, 255.0) });
        let (t_min, t_max) = light.range(temp_code, if v2 { (0.0, 1000.0) } else { (0.0, 255.0) });
        values.insert(bright_code.into(), (js::round(b_min + ((b_max - b_min) * target.brightness) / 100.0) as i64).into());
        let t = (target.rendered_cct - cfg.white_min_k) / (cfg.white_max_k - cfg.white_min_k);
        values.insert(temp_code.into(), (js::round(t_min + (t_max - t_min) * t.clamp(0.0, 1.0)) as i64).into());
        values
    }

    /// Curva del día para el gráfico: qué va a hacer la luz en las próximas 24 h.
    pub fn preview(&self, step_minutes: f64, hours: f64) -> Vec<PreviewPoint> {
        let cfg = self.config();
        let snap = self.weather.cached();
        // Se alinea a la hora en punto para que el gráfico tenga marcas en horas redondas
        // y no se mueva en cada refresco.
        let start = ((js::now_ms() - 2.0 * 3_600_000.0) / 3_600_000.0).floor() * 3_600_000.0;
        let limit = (hours * 60.0) / step_minutes;
        let mut out = Vec::new();
        let mut i = 0.0;
        while i <= limit {
            let at = start + i * step_minutes * 60_000.0;
            let pos = solar_position(at, cfg.latitude, cfg.longitude);
            let cloud = if cfg.use_clouds { cloud_now(snap.as_deref(), at, pos.elevation).value } else { 0.0 };
            let (sky, target) = evaluate(pos.elevation, cloud, &cfg);
            out.push(PreviewPoint {
                at,
                cct: target.rendered_cct,
                brightness: if target.on { target.brightness } else { 0.0 },
                elevation: pos.elevation,
                illuminance: sky.illuminance,
                on: target.on,
            });
            i += 1.0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeviceConfig;
    use crate::tuya::fake::{FakeBulb, KEY};
    use serde_json::json;
    use tokio::time::{sleep, timeout};

    const APAGADA: &str = r#"{"20":false,"21":"white","22":500,"23":0}"#;

    /// Una luz real (de mentira) conectada y el modo corriendo con un objetivo ya calculado.
    async fn escena(initial: &str, target: LightTarget) -> (Arc<Daylight>, Arc<LightManager>, FakeBulb) {
        let bulb = FakeBulb::with(*KEY, initial).await;
        let mut cfg = DeviceConfig {
            id: "devid123".into(),
            name: "luz test".into(),
            key: String::from_utf8(KEY.to_vec()).unwrap(),
            version: "3.5".into(),
            ip: Some("127.0.0.1".into()),
            ..Default::default()
        };
        for (dp, code) in
            [("20", "switch_led"), ("21", "work_mode"), ("22", "bright_value_v2"), ("23", "temp_value_v2"), ("24", "colour_data_v2")]
        {
            cfg.dps.insert(dp.into(), code.into());
        }
        let manager = LightManager::with_port(vec![cfg], Hub::new(), bulb.port);
        let daylight = Daylight::new(manager.clone(), Hub::new());
        {
            let mut st = daylight.lock();
            st.running = true; // sin start(): no toca config/modes.json ni sale a buscar el clima
            st.config = default_daylight();
            st.last_target = Some(target);
        }
        for _ in 0..300 {
            if manager.get("devid123").is_some_and(|l| l.is_online() && l.state().contains_key("switch_led")) {
                return (daylight, manager, bulb);
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("no conectó");
    }

    fn objetivo(on: bool) -> LightTarget {
        LightTarget { on, mode: LampMode::White, cct: 5000.0, rendered_cct: 5000.0, brightness: 80.0, hsv: None, night_blend: 0.0 }
    }

    fn prender() -> Map<String, Value> {
        json!({ "20": true }).as_object().unwrap().clone()
    }

    /// Junta los DPs de todos los sets que llegan hasta que el foco se queda quieto.
    async fn sets_hasta_que_para(bulb: &mut FakeBulb) -> Option<Map<String, Value>> {
        let mut last: Option<Map<String, Value>> = None;
        while let Ok(Some(set)) = timeout(Duration::from_millis(600), bulb.sets.recv()).await {
            let dps = set["data"]["dps"].as_object().unwrap().clone();
            last.get_or_insert_with(Map::new).extend(dps);
        }
        last
    }

    #[tokio::test]
    async fn una_luz_que_prenden_toma_el_color_del_cielo_al_toque() {
        let (_daylight, _manager, mut bulb) = escena(APAGADA, objetivo(true)).await;
        bulb.push.send(prender()).unwrap(); // la prenden con la tecla
        let dps = sets_hasta_que_para(&mut bulb).await.expect("tendría que haberla ajustado");
        assert_eq!(dps["21"], json!("white"));
        assert_eq!(dps["22"], json!(802)); // 10 + 990 · 80 %
        assert_eq!(dps["23"], json!(605)); // 5000 K en el rango 2700–6500 K
    }

    #[tokio::test]
    async fn no_prende_una_luz_que_conecto_apagada() {
        let (daylight, _manager, mut bulb) = escena(APAGADA, objetivo(true)).await;
        daylight.apply(&objetivo(true), &default_daylight()).await;
        assert!(sets_hasta_que_para(&mut bulb).await.is_none());
        assert!(daylight.lock().externally_off.contains("devid123"));
        // ...pero en cuanto la prenden, se suma.
        bulb.push.send(prender()).unwrap();
        assert!(sets_hasta_que_para(&mut bulb).await.is_some());
        assert!(!daylight.lock().externally_off.contains("devid123"));
    }

    #[tokio::test]
    async fn de_noche_con_apagar_respeta_que_la_prendan_a_mano() {
        let (_daylight, _manager, mut bulb) = escena(APAGADA, objetivo(false)).await;
        bulb.push.send(prender()).unwrap();
        assert!(sets_hasta_que_para(&mut bulb).await.is_none());
    }

    #[tokio::test]
    async fn con_el_modo_parado_no_hace_nada() {
        let (daylight, _manager, mut bulb) = escena(APAGADA, objetivo(true)).await;
        daylight.lock().running = false;
        bulb.push.send(prender()).unwrap();
        assert!(sets_hasta_que_para(&mut bulb).await.is_none());
    }

    #[test]
    fn sanea_la_config_como_el_server_node() {
        let d = default_daylight();
        let c = sanitize_daylight(
            &json!({ "latitude": 95, "longitude": "abc", "minBrightness": 80, "maxBrightness": 50, "placeName": 12345, "nightBehaviour": "raro", "intervalSec": 5 }),
            &d,
        );
        assert_eq!(c.latitude, 90.0);
        assert_eq!(c.longitude, d.longitude);
        assert_eq!((c.min_brightness, c.max_brightness), (80.0, 80.0));
        assert_eq!(c.place_name, "12345");
        assert_eq!(c.night_behaviour, NightBehaviour::Calido);
        assert_eq!(c.interval_sec, 20.0);
        assert_eq!(sanitize_daylight(&json!({ "placeName": "x".repeat(200) }), &d).place_name.len(), 120);
    }

    #[test]
    fn la_nubosidad_sin_datos_es_cero() {
        let c = cloud_now(None, 0.0, 30.0);
        assert_eq!((c.value, c.source), (0.0, CloudSource::SinDatos));
    }

    #[test]
    fn el_estado_sale_con_los_nombres_del_front() {
        let sky = SkyStatus { sky: crate::model::daylight::sky_light(10.0, 0.0, 0.5, false), azimuth: 270.0, at: 1.0 };
        let text = js::stringify(&sky);
        assert!(text.starts_with(r#"{"elevation":10,"cloudCover":0,"illuminance":"#));
        assert!(text.ends_with(r#""phase":"dia","azimuth":270,"at":1}"#));
        assert_eq!(js::stringify(&Cloud { value: 0.5, source: CloudSource::SinDatos }), r#"{"value":0.5,"source":"sin datos"}"#);
    }
}
