//! Horarios: prender o apagar luces solas a una hora (o con el amanecer/atardecer), ciertos
//! días o una sola vez, con un fundido opcional (amanecer gradual / apagado de a poco).
//!
//! Corre en el server: si la Mac está dormida a esa hora no pasa nada, pero al despertarse
//! se hace lo que quedó pendiente de los últimos `GRACE_MS`.

use crate::clock::{SystemZone, Zone, system_timezone};
use crate::config;
use crate::daylight_mode::Daylight;
use crate::hub::{Hub, log};
use crate::js;
use crate::lights::{Light, LightManager};
use crate::model::colour::{ColourVersion, Hsv, decode_colour, encode_colour};
use crate::model::solar::sun_times;
use crate::party::Party;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// Si el server no estaba andando a la hora justa (Mac dormida, reinicio), se hace igual
/// mientras no hayan pasado más de esto.
const GRACE_MS: f64 = 15.0 * 60_000.0;
/// Cada cuánto se mira el reloj como mínimo (el sueño de la Mac no cuenta para `sleep`).
const CHECK_EVERY_MS: f64 = 10_000.0;
const MAX_FADE_MIN: f64 = 120.0;
const MAX_OFFSET_MIN: f64 = 180.0;
/// Fundidos largos: un paso cada tanto, sin pasar de RAMP_MAX_STEPS órdenes.
const RAMP_MIN_STEP_MS: f64 = 1500.0;
const RAMP_MAX_STEPS: f64 = 240.0;
/// Una luz que ya estaba prendida pasa al look elegido con este fundido.
const LOOK_TRANSITION_MS: f64 = 2000.0;
const POWER_CODES: [&str; 4] = ["switch_led", "switch", "led_switch", "switch_1"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    Time,
    Sunrise,
    Sunset,
}

/// Cómo se prende: como estaba, siguiendo al sol (arranca luz natural) o en blanco con
/// brillo y temperatura elegidos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LookKind {
    Keep,
    Natural,
    White,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LastRun {
    /// La hora que tocaba (no la hora en que corrió).
    pub at: f64,
    pub ok: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub enabled: bool,
    pub action: Action,
    pub trigger: Trigger,
    /// "HH:MM" (hora local de la Mac), para `trigger: time`.
    pub time: String,
    /// Minutos antes (-) o después (+) del amanecer/atardecer.
    pub offset_min: f64,
    /// 0 = domingo … 6 = sábado. Vacío: una sola vez (se desactiva después de correr).
    pub days: Vec<u32>,
    /// Ids de las luces; vacío = todas.
    pub lights: Vec<String>,
    pub look: LookKind,
    /// Para `look: white`, en % (brillo 1-100; temperatura 0 cálida - 100 fría).
    pub brightness: f64,
    pub temperature: f64,
    /// Minutos de fundido: al prender arranca tenue y cálida y sube; al apagar baja hasta apagarse.
    pub fade_min: f64,
    /// Desde cuándo vale: lo que tocaba antes de crearlo o editarlo no se hace.
    pub armed_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LastRun>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            action: Action::On,
            trigger: Trigger::Time,
            time: "07:00".into(),
            offset_min: 0.0,
            days: (0..7).collect(),
            lights: Vec::new(),
            look: LookKind::Keep,
            brightness: 60.0,
            temperature: 20.0,
            fade_min: 0.0,
            armed_at: 0.0,
            last: None,
        }
    }
}

/// "7:5", "07:05" → (7, 5).
fn parse_hm(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<u32>().ok()?, m.trim().get(..2.min(m.trim().len()))?.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

pub fn sanitize_schedule(input: &Value, base: &Schedule) -> Schedule {
    let mut c = match js::to_value(base) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    if let Value::Object(input) = input {
        c.extend(input.clone());
    }
    let num = |k: &str, lo: f64, hi: f64, fallback: f64| js::finite_number(c.get(k)).map_or(fallback, |v| v.max(lo).min(hi));
    let time = js::nullish(c.get("time"))
        .map(js::string)
        .and_then(|t| parse_hm(&t))
        .map_or_else(|| base.time.clone(), |(h, m)| format!("{h:02}:{m:02}"));
    let days = match c.get("days") {
        Some(Value::Array(list)) => {
            let mut days: Vec<u32> =
                list.iter().filter_map(|d| js::finite_number(Some(d))).filter(|d| (0.0..7.0).contains(d)).map(|d| d as u32).collect();
            days.sort_unstable();
            days.dedup();
            days
        }
        _ => base.days.clone(),
    };
    let lights = match c.get("lights") {
        Some(Value::Array(list)) => {
            let mut seen = HashSet::new();
            list.iter().filter(|v| !v.is_null()).map(js::string).filter(|id| !id.is_empty() && seen.insert(id.clone())).collect()
        }
        _ => base.lights.clone(),
    };
    Schedule {
        id: js::nullish(c.get("id")).map(js::string).unwrap_or_default().chars().take(40).collect(),
        enabled: js::truthy_opt(c.get("enabled")),
        action: if c.get("action").and_then(Value::as_str) == Some("off") { Action::Off } else { Action::On },
        trigger: match c.get("trigger").and_then(Value::as_str) {
            Some("sunrise") => Trigger::Sunrise,
            Some("sunset") => Trigger::Sunset,
            _ => Trigger::Time,
        },
        time,
        offset_min: js::round(num("offsetMin", -MAX_OFFSET_MIN, MAX_OFFSET_MIN, base.offset_min)),
        days,
        lights,
        look: match c.get("look").and_then(Value::as_str) {
            Some("natural") => LookKind::Natural,
            Some("white") => LookKind::White,
            _ => LookKind::Keep,
        },
        brightness: js::round(num("brightness", 1.0, 100.0, base.brightness)),
        temperature: js::round(num("temperature", 0.0, 100.0, base.temperature)),
        fade_min: num("fadeMin", 0.0, MAX_FADE_MIN, base.fade_min),
        armed_at: num("armedAt", 0.0, f64::MAX, base.armed_at),
        last: c.get("last").and_then(|v| serde_json::from_value(v.clone()).ok()),
    }
}

// ---------------------------------------------------------------------------
// Cuándo toca
// ---------------------------------------------------------------------------

/// Dónde está la casa, para el amanecer y el atardecer.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

/// La vez que toca el día `offset` (0 hoy, 1 mañana, -1 ayer) contando desde `now`, si toca.
fn occurrence_on(s: &Schedule, zone: &dyn Zone, now: f64, offset: i32, place: Place) -> Option<f64> {
    let today = zone.parts(now);
    let noon = zone.at(today.year, today.month, today.day as i32 + offset, 12, 0);
    let date = zone.parts(noon);
    if !s.days.is_empty() && !s.days.contains(&date.weekday) {
        return None;
    }
    let sun = |pick: fn(&crate::model::solar::SunTimes) -> Option<f64>| {
        pick(&sun_times(noon, place.latitude, place.longitude)).map(|t| t + s.offset_min * 60_000.0)
    };
    match s.trigger {
        Trigger::Time => {
            let (h, m) = parse_hm(&s.time)?;
            Some(zone.at(date.year, date.month, date.day as i32, h, m))
        }
        Trigger::Sunrise => sun(|t| t.sunrise),
        Trigger::Sunset => sun(|t| t.sunset),
    }
}

/// La última vez que tocaba, hasta `now` inclusive (mira hoy y ayer: alcanza para el margen).
pub fn latest(s: &Schedule, zone: &dyn Zone, now: f64, place: Place) -> Option<f64> {
    [0, -1].into_iter().filter_map(|d| occurrence_on(s, zone, now, d, place)).filter(|&t| t <= now).reduce(f64::max)
}

/// La próxima vez que toca, después de `now`.
pub fn next(s: &Schedule, zone: &dyn Zone, now: f64, place: Place) -> Option<f64> {
    (0..=8).filter_map(|d| occurrence_on(s, zone, now, d, place)).filter(|&t| t > now).reduce(f64::min)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Due {
    No,
    /// Toca ahora (o tocó hace poco).
    Fire(f64),
    /// Tocó cuando el server no andaba y ya es tarde para hacerlo.
    Missed(f64),
}

pub fn due(s: &Schedule, zone: &dyn Zone, now: f64, place: Place) -> Due {
    if !s.enabled {
        return Due::No;
    }
    // Una vez por día como mucho: si cambia la ciudad o la zona horaria, la hora del sol de hoy
    // se mueve y no tiene que volver a correr (salvo que lo hayan editado después).
    let ran_today = |at: f64| {
        s.last.as_ref().is_some_and(|l| {
            let (a, b) = (zone.parts(at), zone.parts(l.at));
            l.at > s.armed_at && (a.year, a.month, a.day) == (b.year, b.month, b.day)
        })
    };
    match latest(s, zone, now, place) {
        Some(at) if at > s.armed_at && s.last.as_ref().is_none_or(|l| at > l.at) && !ran_today(at) => {
            if now - at <= GRACE_MS {
                Due::Fire(at)
            } else {
                Due::Missed(at)
            }
        }
        _ => Due::No,
    }
}

// ---------------------------------------------------------------------------
// Qué se le manda a cada luz
// ---------------------------------------------------------------------------

/// Qué DPs entiende una luz y con qué rangos.
struct Caps {
    power: &'static str,
    mode: bool,
    bright: Option<(&'static str, f64, f64)>,
    temp: Option<(&'static str, f64, f64)>,
    colour: Option<(&'static str, ColourVersion)>,
}

impl Caps {
    /// Prendida según su propio DP de encendido (no todas usan `switch_led`).
    fn is_on(&self, state: &Map<String, Value>) -> bool {
        js::truthy_opt(state.get(self.power))
    }

    fn of(light: &Light, state: &Map<String, Value>) -> Self {
        let codes: HashSet<String> = light.dp_map().into_values().chain(state.keys().cloned()).collect();
        let has = |c: &str| codes.contains(c);
        let ranged = |code: &'static str, fallback: (f64, f64)| {
            let (min, max) = light.range(code, fallback);
            (code, min, max)
        };
        Self {
            power: POWER_CODES.into_iter().find(|c| has(c)).unwrap_or("switch_led"),
            mode: has("work_mode"),
            bright: if has("bright_value_v2") {
                Some(ranged("bright_value_v2", (10.0, 1000.0)))
            } else if has("bright_value") {
                Some(ranged("bright_value", (25.0, 255.0)))
            } else {
                None
            },
            temp: if has("temp_value_v2") {
                Some(ranged("temp_value_v2", (0.0, 1000.0)))
            } else if has("temp_value") {
                Some(ranged("temp_value", (0.0, 255.0)))
            } else {
                None
            },
            colour: if has("colour_data_v2") {
                Some(("colour_data_v2", ColourVersion::V2))
            } else if has("colour_data") {
                Some(("colour_data", ColourVersion::V1))
            } else {
                None
            },
        }
    }
}

/// Lo que muestra una luz, en unidades del foco.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    White { bright: f64, temp: Option<f64> },
    Colour(Hsv),
}

impl Look {
    /// Blanco con brillo y temperatura en %.
    fn white(caps: &Caps, brightness: f64, temperature: f64) -> Option<Self> {
        let (_, b_min, b_max) = caps.bright?;
        Some(Look::White {
            bright: b_min + (b_max - b_min) * brightness / 100.0,
            temp: caps.temp.map(|(_, t_min, t_max)| t_min + (t_max - t_min) * temperature / 100.0),
        })
    }

    /// Lo que dicen unos valores por code (el estado de la luz o lo que pide luz natural).
    fn read(caps: &Caps, values: &Map<String, Value>) -> Option<Self> {
        let in_colour = values.get("work_mode").and_then(Value::as_str) == Some("colour");
        if in_colour
            && let Some((code, version)) = caps.colour
            && let Some(hsv) = values.get(code).and_then(|v| decode_colour(version, v))
        {
            return Some(Look::Colour(hsv));
        }
        let (code, ..) = caps.bright?;
        Some(Look::White {
            bright: values.get(code).and_then(Value::as_f64)?,
            temp: caps.temp.and_then(|(code, ..)| values.get(code).and_then(Value::as_f64)),
        })
    }

    fn mode(self) -> &'static str {
        match self {
            Look::White { .. } => "white",
            Look::Colour(_) => "colour",
        }
    }

    /// Lo más tenue posible; `warm` además la lleva a lo más cálido (para arrancar un amanecer).
    fn dimmest(self, caps: &Caps, warm: bool) -> Self {
        match self {
            Look::White { temp, .. } => Look::White {
                bright: caps.bright.map_or(0.0, |(_, min, _)| min),
                temp: if warm { caps.temp.map(|(_, min, _)| min).or(temp) } else { temp },
            },
            Look::Colour(hsv) => Look::Colour(Hsv { v: 0.01, ..hsv }),
        }
    }

    /// De `self` a `to`: el brillo se interpola en raíz cuadrada (arranca lento al subir y
    /// termina lento al bajar, que es como lo ve el ojo); la temperatura, lineal.
    fn lerp(self, to: Self, t: f64) -> Self {
        if t >= 1.0 {
            return to; // el último paso cae justo en el objetivo, sin redondeos
        }
        let perceptual = |a: f64, b: f64| {
            let (a, b) = (a.max(0.0).sqrt(), b.max(0.0).sqrt());
            (a + (b - a) * t).powi(2)
        };
        match (self, to) {
            (Look::White { bright: a, temp: ta }, Look::White { bright: b, temp: tb }) => Look::White {
                bright: perceptual(a, b),
                temp: match (ta, tb) {
                    (Some(x), Some(y)) => Some(x + (y - x) * t),
                    (_, y) => y,
                },
            },
            (Look::Colour(a), Look::Colour(b)) => Look::Colour(Hsv { v: perceptual(a.v, b.v), ..b }),
            _ => to,
        }
    }

    /// Los valores por code (sin el encendido).
    fn values(self, caps: &Caps, with_mode: bool) -> Map<String, Value> {
        let mut v = Map::new();
        match self {
            Look::White { bright, temp } => {
                if with_mode && caps.mode {
                    v.insert("work_mode".into(), "white".into());
                }
                if let Some((code, ..)) = caps.bright {
                    v.insert(code.into(), (js::round(bright) as i64).into());
                }
                if let (Some((code, ..)), Some(temp)) = (caps.temp, temp) {
                    v.insert(code.into(), (js::round(temp) as i64).into());
                }
            }
            Look::Colour(hsv) => {
                if with_mode && caps.mode {
                    v.insert("work_mode".into(), "colour".into());
                }
                if let Some((code, version)) = caps.colour {
                    v.insert(code.into(), encode_colour(version, hsv).into());
                }
            }
        }
        v
    }
}

/// ¿El foco sigue como lo dejamos? Si alguien lo tocó (la web, la app, la tecla, otro modo)
/// el fundido se corta. Se acepta también el paso anterior por si su eco llega tarde.
fn still_ours(state: &Map<String, Value>, sent: &[&Map<String, Value>]) -> bool {
    let close = |code: &str, got: &Value, want: &Value| match (got, want) {
        (Value::Number(g), Value::Number(w)) => (g.as_f64().unwrap_or(0.0) - w.as_f64().unwrap_or(0.0)).abs() <= 3.0,
        (Value::String(_), Value::String(_)) if code.starts_with("colour_data") => {
            let version = ColourVersion::of_code(code);
            match (decode_colour(version, got), decode_colour(version, want)) {
                (Some(a), Some(b)) => {
                    let dh = (a.h - b.h).abs() % 360.0;
                    dh.min(360.0 - dh) <= 3.0 && (a.s - b.s).abs() <= 0.02 && (a.v - b.v).abs() <= 0.02
                }
                _ => got == want,
            }
        }
        _ => got == want,
    };
    sent.iter().any(|frame| frame.iter().all(|(code, want)| state.get(code).is_none_or(|got| close(code, got, want))))
}

/// Mientras un horario funde una luz, luz natural no la toca. Se suelta al terminar, aunque el
/// fundido se corte a la mitad.
struct Hold {
    daylight: Arc<Daylight>,
    id: String,
}

impl Hold {
    fn new(daylight: &Arc<Daylight>, id: &str) -> Self {
        daylight.hold(id);
        Self { daylight: daylight.clone(), id: id.to_string() }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.daylight.release(&self.id);
    }
}

// ---------------------------------------------------------------------------
// El planificador
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct ScheduleView {
    #[serde(flatten)]
    pub schedule: Schedule,
    pub next: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SchedulesStatus {
    pub schedules: Vec<ScheduleView>,
    /// Zona horaria de la Mac: las horas de los horarios son de ahí.
    pub timezone: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunResult {
    pub ok: bool,
    pub note: String,
}

struct State {
    list: Vec<Schedule>,
    /// Fundidos en curso, por luz: uno nuevo sobre la misma luz corta el anterior.
    ramps: HashMap<String, JoinHandle<()>>,
}

pub struct Scheduler {
    manager: Arc<LightManager>,
    party: Arc<Party>,
    daylight: Arc<Daylight>,
    hub: Hub,
    zone: Box<dyn Zone>,
    timezone: String,
    persist: bool,
    /// Despierta al bucle cuando cambia la lista.
    wake: Notify,
    state: Mutex<State>,
}

impl Scheduler {
    pub fn new(manager: Arc<LightManager>, party: Arc<Party>, daylight: Arc<Daylight>, hub: Hub) -> Arc<Self> {
        let timezone = system_timezone().unwrap_or_else(|| daylight.config().timezone);
        Arc::new(Self {
            manager,
            party,
            daylight,
            hub,
            zone: Box::new(SystemZone),
            timezone,
            persist: true,
            wake: Notify::new(),
            state: Mutex::new(State { list: config::load_schedules(), ramps: HashMap::new() }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn place(&self) -> Place {
        let c = self.daylight.config();
        Place { latitude: c.latitude, longitude: c.longitude }
    }

    pub fn status(&self) -> SchedulesStatus {
        let (now, place) = (js::now_ms(), self.place());
        let list = self.lock().list.clone();
        SchedulesStatus {
            schedules: list
                .into_iter()
                .map(|s| {
                    let next = if s.enabled { next(&s, &*self.zone, now, place) } else { None };
                    ScheduleView { schedule: s, next }
                })
                .collect(),
            timezone: self.timezone.clone(),
        }
    }

    /// Se guarda con el lock tomado: dos cambios casi juntos (una edición y una vuelta del
    /// bucle) no pueden escribirse en desorden.
    fn save(&self, st: &State) {
        if self.persist {
            config::save_schedules(&st.list);
        }
    }

    /// Ya sin el lock: que el bucle recalcule y la web se entere.
    fn announce(&self) {
        self.wake.notify_one();
        self.hub.emit_with("schedules", || self.status());
    }

    pub fn create(&self, input: &Value) -> Schedule {
        let mut s = sanitize_schedule(input, &Schedule::default());
        s.id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
        s.armed_at = js::now_ms();
        s.last = None;
        {
            let mut st = self.lock();
            st.list.push(s.clone());
            self.save(&st);
        }
        log(format!("horario nuevo: {}", describe(&s)));
        self.announce();
        s
    }

    pub fn update(&self, id: &str, input: &Value) -> Option<Schedule> {
        let s = {
            let mut st = self.lock();
            let slot = st.list.iter_mut().find(|s| s.id == id)?;
            let mut s = sanitize_schedule(input, slot);
            s.id = slot.id.clone();
            s.last = slot.last.clone();
            // Lo que ya tocaba antes de editarlo no se hace de golpe.
            s.armed_at = js::now_ms();
            *slot = s.clone();
            self.save(&st);
            s
        };
        self.announce();
        Some(s)
    }

    pub fn delete(&self, id: &str) -> bool {
        {
            let mut st = self.lock();
            let before = st.list.len();
            st.list.retain(|s| s.id != id);
            if st.list.len() == before {
                return false;
            }
            self.save(&st);
        }
        self.announce();
        true
    }

    /// "Probar ahora": hace ya lo que diga `input` (lo que está en el editor, guardado o no).
    pub async fn try_now(self: &Arc<Self>, input: &Value) -> RunResult {
        let s = sanitize_schedule(input, &Schedule::default());
        log(format!("horario {}: lo pruebo ahora", describe(&s)));
        let (ok, note) = self.fire(&s).await;
        RunResult { ok, note }
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let woken = me.wake.notified();
                let now = js::now_ms();
                let wait = me.check(now).map_or(CHECK_EVERY_MS, |next| (next - now).clamp(200.0, CHECK_EVERY_MS));
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs_f64(wait / 1000.0)) => {}
                    _ = woken => {}
                }
            }
        });
    }

    /// Corre lo que toca y devuelve cuándo es lo próximo.
    fn check(self: &Arc<Self>, now: f64) -> Option<f64> {
        let place = self.place();
        let mut fire = Vec::new();
        let mut soonest: Option<f64> = None;
        let changed = {
            let mut st = self.lock();
            let mut changed = false;
            for s in st.list.iter_mut() {
                match due(s, &*self.zone, now, place) {
                    Due::No => {}
                    Due::Fire(at) => {
                        s.last = Some(LastRun { at, ok: true, note: String::new() });
                        fire.push((s.clone(), at));
                        changed = true;
                    }
                    Due::Missed(at) => {
                        log(format!("horario {}: no corrió a su hora (el server no andaba, ¿la Mac dormía?)", describe(s)));
                        s.last = Some(LastRun { at, ok: false, note: "No corrió: a esa hora el server no andaba (¿la Mac dormía?)".into() });
                        changed = true;
                    }
                }
                if matches!(s.last.as_ref(), Some(l) if l.at > s.armed_at) && s.days.is_empty() && s.enabled {
                    s.enabled = false; // era para una sola vez
                    changed = true;
                }
                if s.enabled
                    && let Some(n) = next(s, &*self.zone, now, place)
                {
                    soonest = Some(soonest.map_or(n, |m: f64| m.min(n)));
                }
            }
            if changed {
                self.save(&st);
            }
            changed
        };
        if changed {
            self.announce();
        }
        for (s, at) in fire {
            let me = self.clone();
            tokio::spawn(async move {
                log(format!("horario {}", describe(&s)));
                let (ok, note) = me.fire(&s).await;
                me.record(&s.id, at, ok, note);
            });
        }
        soonest
    }

    fn record(&self, id: &str, at: f64, ok: bool, note: String) {
        {
            let mut st = self.lock();
            let Some(s) = st.list.iter_mut().find(|s| s.id == id && s.last.as_ref().is_some_and(|l| l.at == at)) else { return };
            s.last = Some(LastRun { at, ok, note });
            self.save(&st);
        }
        self.announce();
    }

    /// Hace lo que dice el horario. Devuelve si salió y un resumen para mostrar.
    async fn fire(self: &Arc<Self>, s: &Schedule) -> (bool, String) {
        let lights: Vec<Arc<Light>> =
            if s.lights.is_empty() { self.manager.all() } else { s.lights.iter().filter_map(|id| self.manager.get(id)).collect() };
        if lights.is_empty() {
            return (false, "No hay luces para este horario".into());
        }
        match s.action {
            // La fiesta prende las luces en cada vuelta: para apagar, hay que terminarla.
            Action::Off if self.party.running() => {
                log("horario: termino la fiesta para apagar");
                self.party.stop(Some(false)).await;
            }
            Action::On if s.look == LookKind::Natural && !self.daylight.running() => {
                if self.party.running() {
                    self.party.stop(Some(false)).await;
                }
                self.daylight.start(None);
            }
            _ => {}
        }
        let (mut done, mut offline) = (0, Vec::new());
        for light in &lights {
            if !light.is_online() {
                offline.push(light.name());
                continue;
            }
            if let Some(old) = self.lock().ramps.remove(&light.id) {
                old.abort();
            }
            let result = match s.action {
                Action::On => self.turn_on(light, s).await,
                Action::Off => self.turn_off(light, s).await,
            };
            match result {
                Ok(()) => done += 1,
                Err(e) => {
                    log(format!("horario {}: {e}", light.name()));
                    offline.push(light.name());
                }
            }
        }
        let verb = if s.action == Action::On { "Prendió" } else { "Apagó" };
        let total = lights.len();
        let mut note = match (done, offline.is_empty()) {
            (0, _) => format!("Ninguna luz conectada ({})", offline.join(", ")),
            (n, true) if n == 1 => format!("{verb} la luz"),
            (n, true) => format!("{verb} las {n} luces"),
            (n, false) => format!("{verb} {n} de {total} ({} sin conexión)", offline.join(", ")),
        };
        if done > 0 && s.fade_min > 0.0 {
            note += &format!(" · de a poco, en {} min", js::num_string(js::round(s.fade_min * 10.0) / 10.0));
        }
        if done < total {
            log(format!("horario: {note}"));
        }
        (done > 0, note)
    }

    async fn turn_on(self: &Arc<Self>, light: &Arc<Light>, s: &Schedule) -> Result<(), String> {
        // Lo que estuviera fundiendo otro (luz natural, un cambio con transición) se corta acá.
        light.cancel_fade();
        let state = light.state();
        let caps = Caps::of(light, &state);
        let on = caps.is_on(&state);
        // Con luz natural corriendo, el color lo pone el sol; si no (o si el modo no tiene uno
        // para dar, p. ej. de noche con "apagar"), el look del horario.
        let natural = self.daylight.running();
        let sky = if natural { self.daylight.target_values(light).and_then(|v| Look::read(&caps, &v)) } else { None };
        let chosen = if s.look == LookKind::White { Look::white(&caps, s.brightness, s.temperature) } else { None };
        if natural && sky.is_none() && chosen.is_none() {
            // Luz natural recién arrancada (todavía no calculó el cielo): sólo se prende y la
            // ajusta el modo en su primera vuelta, sin un fundido que lo trabe.
            return if on { Ok(()) } else { light.set(&power(&caps, true), 0.0).await };
        }
        let target = sky.or(chosen);
        if on {
            // Ya estaba prendida: si hay un look elegido, pasa a ese de a poco. Luz natural ya
            // se ocupa de las suyas.
            if let (Some(look), false) = (target, natural) {
                light.set(&look.values(&caps, true), LOOK_TRANSITION_MS).await?;
            }
            return Ok(());
        }
        let fade_ms = s.fade_min * 60_000.0;
        let target = target.or_else(|| if fade_ms > 0.0 { Look::read(&caps, &state) } else { None });
        let power = power(&caps, true);
        let Some(target) = target.filter(|_| fade_ms > 0.0) else {
            // Sin fundido: el look primero, con la luz todavía apagada (el foco lo acepta y no
            // se prende), y después el encendido: así no hay un destello del color viejo.
            if let Some(look) = target {
                light.set(&look.values(&caps, true), 0.0).await?;
            }
            return light.set(&power, 0.0).await;
        };
        let hold = Hold::new(&self.daylight, &light.id);
        let start = target.dimmest(&caps, true);
        let first = start.values(&caps, true);
        light.set(&first, 0.0).await?;
        light.set(&power, 0.0).await?;
        let me = self.clone();
        let light2 = light.clone();
        let task = tokio::spawn(async move {
            let _hold = hold;
            let light = light2;
            let name = light.name();
            match me.ramp(&light, &caps, start, target, fade_ms, first).await {
                Ok(()) => log(format!("horario {name}: terminó de prender")),
                Err(why) => {
                    log(format!("horario {name}: corto el amanecer ({why})"));
                    // Si la apagaron recién prendida, que no quede guardada al mínimo.
                    restore_if_off(&light, &caps, target).await;
                }
            }
        });
        self.lock().ramps.insert(light.id.clone(), task);
        Ok(())
    }

    async fn turn_off(self: &Arc<Self>, light: &Arc<Light>, s: &Schedule) -> Result<(), String> {
        // Un fundido ajeno a medias (p. ej. luz natural acomodándose) haría creer que la tocaron.
        light.cancel_fade();
        let state = light.state();
        let caps = Caps::of(light, &state);
        let fade_ms = s.fade_min * 60_000.0;
        let current = Look::read(&caps, &state);
        let (Some(from), true, true) = (current, fade_ms > 0.0, caps.is_on(&state)) else {
            return light.set(&power(&caps, false), 0.0).await;
        };
        let hold = Hold::new(&self.daylight, &light.id);
        let to = from.dimmest(&caps, false);
        let me = self.clone();
        let light2 = light.clone();
        let task = tokio::spawn(async move {
            let _hold = hold;
            let light = light2;
            let name = light.name();
            if let Err(why) = me.ramp(&light, &caps, from, to, fade_ms, from.values(&caps, false)).await {
                log(format!("horario {name}: corto el apagado ({why})"));
                // Si la apagaron a mano a mitad de camino, igual vuelve a su brillo de siempre.
                restore_if_off(&light, &caps, from).await;
                return;
            }
            // Apagada, y de vuelta a su brillo de siempre (el foco lo guarda sin prenderse):
            // la próxima vez que la prendan no arranca al 1 %.
            let result = async {
                light.set(&power(&caps, false), 0.0).await?;
                light.set(&from.values(&caps, false), 0.0).await
            };
            match result.await {
                Ok(()) => log(format!("horario {name}: apagada")),
                Err(e) => log(format!("horario {name}: {e}")),
            }
        });
        self.lock().ramps.insert(light.id.clone(), task);
        Ok(())
    }

    /// Lleva la luz de `from` a `to` en `ms`. `sent` es lo último que se le mandó (o lo que
    /// tiene). Corta si alguien la toca o se desconecta.
    async fn ramp(&self, light: &Arc<Light>, caps: &Caps, from: Look, to: Look, ms: f64, sent: Map<String, Value>) -> Result<(), String> {
        let steps = (ms / RAMP_MIN_STEP_MS).floor().clamp(1.0, RAMP_MAX_STEPS) as u32;
        let step = Duration::from_secs_f64(ms / f64::from(steps) / 1000.0);
        let (mut last, mut prev) = (sent.clone(), sent);
        for i in 1..=steps {
            tokio::time::sleep(step).await;
            check_ours(light, caps, to, &last, &prev)?;
            let frame = from.lerp(to, f64::from(i) / f64::from(steps)).values(caps, false);
            light.set(&frame, 0.0).await?;
            prev = std::mem::replace(&mut last, frame);
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        check_ours(light, caps, to, &last, &prev)
    }
}

fn check_ours(light: &Light, caps: &Caps, look: Look, last: &Map<String, Value>, prev: &Map<String, Value>) -> Result<(), String> {
    if !light.is_online() {
        return Err("se desconectó".into());
    }
    let state = light.state();
    if !caps.is_on(&state) {
        return Err("la apagaron".into());
    }
    // Pasarla a color (o a blanco) también es tocarla, aunque el brillo no cambie.
    let mode_changed = caps.mode && state.get("work_mode").and_then(Value::as_str).is_some_and(|m| m != look.mode());
    if mode_changed || !still_ours(&state, &[last, prev]) {
        return Err("la tocaron".into());
    }
    Ok(())
}

/// Si quedó apagada, se le deja guardado `look` (el foco lo acepta sin prenderse), para que la
/// próxima vez que la prendan no arranque al mínimo.
async fn restore_if_off(light: &Arc<Light>, caps: &Caps, look: Look) {
    if light.is_online() && !caps.is_on(&light.state()) {
        let _ = light.set(&look.values(caps, false), 0.0).await;
    }
}

fn power(caps: &Caps, on: bool) -> Map<String, Value> {
    let mut v = Map::new();
    v.insert(caps.power.into(), on.into());
    v
}

/// Para el log: "07:30 prender (todas)", "atardecer -15 min apagar (2 luces)".
pub fn describe(s: &Schedule) -> String {
    let when = match s.trigger {
        Trigger::Time => s.time.clone(),
        Trigger::Sunrise | Trigger::Sunset => {
            let base = if s.trigger == Trigger::Sunrise { "amanecer" } else { "atardecer" };
            match s.offset_min {
                0.0 => base.to_string(),
                o => format!("{base} {}{} min", if o > 0.0 { "+" } else { "" }, js::num_string(o)),
            }
        }
    };
    let what = if s.action == Action::On { "prender" } else { "apagar" };
    let which = match s.lights.len() {
        0 => "todas".to_string(),
        1 => "1 luz".to_string(),
        n => format!("{n} luces"),
    };
    format!("{when} {what} ({which})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedZone;
    use crate::config::DeviceConfig;
    use crate::model::daylight::{LampMode, LightTarget};
    use crate::tuya::fake::{FakeBulb, KEY};
    use serde_json::json;
    use tokio::time::{sleep, timeout};

    const BA: FixedZone = FixedZone(-180);
    const CASA: Place = Place { latitude: -34.6, longitude: -58.4 };
    const APAGADA: &str = r#"{"20":false,"21":"white","22":500,"23":300,"24":"000003e803e8"}"#;
    const PRENDIDA: &str = r#"{"20":true,"21":"white","22":500,"23":300,"24":"000003e803e8"}"#;

    fn horario(v: Value) -> Schedule {
        sanitize_schedule(&v, &Schedule { id: "h1".into(), ..Default::default() })
    }

    /// Viernes 9/10/2026 a las 14:48 en Buenos Aires.
    fn viernes() -> f64 {
        BA.at(2026, 10, 9, 14, 48)
    }

    #[test]
    fn sanea_lo_que_manda_la_web() {
        let s = horario(json!({
            "action": "off", "trigger": "raro", "time": "7:5", "days": [5, 1, 1, 9, -1, "3"], "lights": ["a", "a", null, ""],
            "look": "white", "brightness": 0, "temperature": 140, "fadeMin": 500, "offsetMin": -999, "enabled": 1
        }));
        assert_eq!((s.action, s.trigger, s.time.as_str()), (Action::Off, Trigger::Time, "07:05"));
        assert_eq!(s.days, [1, 5], "como en JS: \"3\" no es un número");
        assert_eq!(s.lights, ["a"]);
        assert_eq!((s.look, s.brightness, s.temperature, s.fade_min, s.offset_min), (LookKind::White, 1.0, 100.0, 120.0, -180.0));
        assert!(s.enabled);
        // lo inválido no pisa lo que había
        let t = sanitize_schedule(&json!({ "time": "25:00", "days": "lunes" }), &s);
        assert_eq!((t.time.as_str(), t.days.clone()), ("07:05", vec![1, 5]));
        // y se guarda y se vuelve a leer igual
        assert_eq!(sanitize_schedule(&js::to_value(&t), &Schedule::default()), t);
    }

    #[test]
    fn la_proxima_vez_respeta_los_dias() {
        let s = horario(json!({ "time": "07:30", "days": [1, 2, 3, 4, 5] }));
        // viernes a la tarde → el lunes a las 7:30
        assert_eq!(next(&s, &BA, viernes(), CASA), Some(BA.at(2026, 10, 12, 7, 30)));
        // la última fue hoy a la mañana
        assert_eq!(latest(&s, &BA, viernes(), CASA), Some(BA.at(2026, 10, 9, 7, 30)));
        let finde = horario(json!({ "time": "10:00", "days": [0, 6] }));
        assert_eq!(next(&finde, &BA, viernes(), CASA), Some(BA.at(2026, 10, 10, 10, 0)));
        // una sola vez: cualquier día, el primero que llega
        let una = horario(json!({ "time": "14:50", "days": [] }));
        assert_eq!(next(&una, &BA, viernes(), CASA), Some(BA.at(2026, 10, 9, 14, 50)));
    }

    #[test]
    fn con_el_sol() {
        let s = horario(json!({ "trigger": "sunset", "offsetMin": -15 }));
        let at = next(&s, &BA, viernes(), CASA).unwrap();
        let sunset = sun_times(BA.at(2026, 10, 9, 12, 0), CASA.latitude, CASA.longitude).sunset.unwrap();
        assert_eq!(at, sunset - 15.0 * 60_000.0);
        let local = BA.parts(at);
        assert_eq!((local.day, local.hour), (9, 18), "el atardecer de octubre en Buenos Aires es pasadas las 19");
        let amanecer = horario(json!({ "trigger": "sunrise" }));
        let local = BA.parts(next(&amanecer, &BA, viernes(), CASA).unwrap());
        assert_eq!((local.day, local.hour), (10, 6));
    }

    #[test]
    fn cuando_toca() {
        let mut s = horario(json!({ "time": "14:40" }));
        s.armed_at = BA.at(2026, 10, 1, 0, 0);
        let toco = BA.at(2026, 10, 9, 14, 40);
        // 8 minutos tarde (la Mac se despertó recién): se hace igual
        assert_eq!(due(&s, &BA, viernes(), CASA), Due::Fire(toco));
        // ya corrió: no se repite
        s.last = Some(LastRun { at: toco, ok: true, note: String::new() });
        assert_eq!(due(&s, &BA, viernes(), CASA), Due::No);
        // dos horas tarde: se anota que no corrió
        s.last = None;
        assert_eq!(due(&s, &BA, toco + 2.0 * 3_600_000.0, CASA), Due::Missed(toco));
        // creado (o editado) después de la hora: hoy no
        s.armed_at = toco + 1000.0;
        assert_eq!(due(&s, &BA, viernes(), CASA), Due::No);
        // desactivado: nunca
        s.armed_at = 0.0;
        s.enabled = false;
        assert_eq!(due(&s, &BA, viernes(), CASA), Due::No);
        // corrió a las 14:40 y después cambió la ciudad (el del sol se movió a las 14:45): hoy no otra vez
        let mut sol = horario(json!({ "time": "14:45" }));
        sol.armed_at = BA.at(2026, 10, 1, 0, 0);
        sol.last = Some(LastRun { at: toco, ok: true, note: String::new() });
        assert_eq!(due(&sol, &BA, viernes(), CASA), Due::No);
        // ...pero si lo editaron después de correr (lo pasaron a más tarde), sí
        sol.armed_at = toco + 60_000.0;
        assert_eq!(due(&sol, &BA, viernes(), CASA), Due::Fire(BA.at(2026, 10, 9, 14, 45)));
        // a las 00:05 todavía se hace el de las 23:55 de ayer
        let noche = horario(json!({ "time": "23:55" }));
        assert_eq!(due(&noche, &BA, BA.at(2026, 10, 10, 0, 5), CASA), Due::Fire(BA.at(2026, 10, 9, 23, 55)));
    }

    #[test]
    fn el_brillo_sube_como_lo_ve_el_ojo() {
        let (a, b) = (Look::White { bright: 10.0, temp: Some(0.0) }, Look::White { bright: 1000.0, temp: Some(600.0) });
        let Look::White { bright, temp } = a.lerp(b, 0.5) else { unreachable!() };
        assert!((290.0..320.0).contains(&bright), "a mitad de camino va por un tercio: {bright}");
        assert_eq!(temp, Some(300.0));
        assert_eq!(a.lerp(b, 1.0), b);
    }

    // ---- contra un foco simulado ----

    async fn escena(initial: &str) -> (Arc<Scheduler>, FakeBulb) {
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
        let hub = Hub::new();
        let manager = LightManager::with_port(vec![cfg], hub.clone(), bulb.port);
        let scheduler = Arc::new(Scheduler {
            party: Party::new(manager.clone(), hub.clone()),
            daylight: Daylight::new(manager.clone(), hub.clone()),
            manager: manager.clone(),
            hub,
            zone: Box::new(BA),
            timezone: "America/Argentina/Buenos_Aires".into(),
            persist: false,
            wake: Notify::new(),
            state: Mutex::new(State { list: Vec::new(), ramps: HashMap::new() }),
        });
        for _ in 0..300 {
            if manager.get("devid123").is_some_and(|l| l.is_online() && l.state().contains_key("switch_led")) {
                return (scheduler, bulb);
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("no conectó");
    }

    /// Los DPs de cada set que llega, hasta que el foco se queda quieto `quiet` ms.
    async fn sets(bulb: &mut FakeBulb, quiet: u64) -> Vec<Map<String, Value>> {
        let mut out = Vec::new();
        while let Ok(Some(set)) = timeout(Duration::from_millis(quiet), bulb.sets.recv()).await {
            out.push(set["data"]["dps"].as_object().unwrap().clone());
        }
        out
    }

    #[tokio::test]
    async fn prende_con_el_look_elegido_sin_destello() {
        let (scheduler, mut bulb) = escena(APAGADA).await;
        let s = horario(json!({ "look": "white", "brightness": 35, "temperature": 12 }));
        assert_eq!(scheduler.fire(&s).await, (true, "Prendió la luz".into()));
        let got = sets(&mut bulb, 400).await;
        // primero el look con la luz apagada, después el encendido
        assert_eq!(got[0], json!({ "21": "white", "22": 357, "23": 120 }).as_object().unwrap().clone());
        assert_eq!(got[1], json!({ "20": true }).as_object().unwrap().clone());
        assert_eq!(got.len(), 2);
    }

    #[tokio::test]
    async fn como_estaba_es_solo_prender() {
        let (scheduler, mut bulb) = escena(APAGADA).await;
        scheduler.fire(&horario(json!({}))).await;
        assert_eq!(sets(&mut bulb, 400).await, [json!({ "20": true }).as_object().unwrap().clone()]);
    }

    #[tokio::test]
    async fn apaga_de_a_poco_y_deja_el_brillo_como_estaba() {
        let (scheduler, mut bulb) = escena(PRENDIDA).await;
        let s = horario(json!({ "action": "off", "fadeMin": 0.05 })); // 3 s, en 2 pasos
        assert!(scheduler.fire(&s).await.0);
        let got = sets(&mut bulb, 2500).await;
        let brillos: Vec<i64> = got.iter().filter_map(|d| d.get("22").and_then(Value::as_i64)).collect();
        assert_eq!(brillos, [163, 10, 500], "baja (en raíz cuadrada), llega al mínimo y al final se restaura");
        let off = got.iter().position(|d| d.get("20") == Some(&json!(false))).expect("se apagó");
        assert_eq!(got[off + 1], json!({ "22": 500, "23": 300 }).as_object().unwrap().clone(), "restaura recién apagada");
    }

    #[tokio::test]
    async fn si_la_tocan_el_amanecer_se_corta() {
        let (scheduler, mut bulb) = escena(APAGADA).await;
        let s = horario(json!({ "look": "white", "brightness": 100, "temperature": 50, "fadeMin": 0.5 }));
        scheduler.fire(&s).await;
        let inicio = sets(&mut bulb, 300).await;
        assert_eq!(inicio[0], json!({ "21": "white", "22": 10, "23": 0 }).as_object().unwrap().clone(), "arranca tenue y cálida");
        assert_eq!(inicio[1], json!({ "20": true }).as_object().unwrap().clone());
        let paso = timeout(Duration::from_secs(3), bulb.sets.recv()).await.unwrap().unwrap();
        assert!(paso["data"]["dps"]["22"].as_i64().unwrap() > 10, "sube");
        // alguien le cambia el brillo desde la app
        bulb.push.send(json!({ "22": 900 }).as_object().unwrap().clone()).unwrap();
        assert!(sets(&mut bulb, 2500).await.is_empty(), "no la vuelve a pisar");
    }

    #[tokio::test]
    async fn con_luz_natural_amanece_hacia_el_color_del_cielo_sin_que_el_modo_se_meta() {
        let (scheduler, mut bulb) = escena(APAGADA).await;
        scheduler.daylight.fake_running(LightTarget {
            on: true,
            mode: LampMode::White,
            cct: 5000.0,
            rendered_cct: 5000.0,
            brightness: 80.0,
            hsv: None,
            night_blend: 0.0,
        });
        let s = horario(json!({ "look": "white", "brightness": 10, "fadeMin": 0.05 }));
        scheduler.fire(&s).await;
        let got = sets(&mut bulb, 1200).await;
        // si luz natural se metiera al prenderse, acá habría un fundido rápido suyo
        assert_eq!(got.len(), 2, "sólo el arranque y el encendido: {got:?}");
        let resto = sets(&mut bulb, 2500).await;
        let ultimo = resto.last().expect("siguió subiendo");
        assert_eq!((ultimo["22"].as_i64(), ultimo["23"].as_i64()), (Some(802), Some(605)), "termina en lo que pide el cielo");
        assert!(scheduler.daylight.target_values(&scheduler.manager.get("devid123").unwrap()).is_some());
    }

    #[tokio::test]
    async fn si_la_apagan_a_mitad_del_apagado_igual_vuelve_a_su_brillo() {
        let (scheduler, mut bulb) = escena(PRENDIDA).await;
        scheduler.fire(&horario(json!({ "action": "off", "fadeMin": 0.5 }))).await;
        let paso = timeout(Duration::from_secs(3), bulb.sets.recv()).await.unwrap().unwrap();
        assert!(paso["data"]["dps"]["22"].as_i64().unwrap() < 500, "baja");
        bulb.push.send(json!({ "20": false }).as_object().unwrap().clone()).unwrap(); // la tecla
        let got = sets(&mut bulb, 2500).await;
        assert_eq!(got, [json!({ "22": 500, "23": 300 }).as_object().unwrap().clone()], "sólo la restaura, apagada");
    }

    #[tokio::test]
    async fn un_fundido_ajeno_a_medias_no_corta_el_apagado() {
        let (scheduler, mut bulb) = escena(PRENDIDA).await;
        let light = scheduler.manager.get("devid123").unwrap();
        // luz natural (o alguien) acomodándola con una transición larga
        let ajeno = light.set(json!({ "bright_value_v2": 900 }).as_object().unwrap(), 6000.0);
        tokio::spawn(ajeno);
        sleep(Duration::from_millis(300)).await;
        scheduler.fire(&horario(json!({ "action": "off", "fadeMin": 0.05 }))).await;
        let got = sets(&mut bulb, 2500).await;
        assert!(got.iter().any(|d| d.get("20") == Some(&json!(false))), "se apagó igual: {got:?}");
    }

    #[tokio::test]
    async fn pasarla_a_color_corta_el_amanecer() {
        let (scheduler, mut bulb) = escena(APAGADA).await;
        scheduler.fire(&horario(json!({ "look": "white", "brightness": 100, "fadeMin": 0.5 }))).await;
        sets(&mut bulb, 300).await;
        timeout(Duration::from_secs(3), bulb.sets.recv()).await.unwrap().unwrap();
        bulb.push.send(json!({ "21": "colour" }).as_object().unwrap().clone()).unwrap(); // escena "Peli"
        assert!(sets(&mut bulb, 2500).await.is_empty(), "no la vuelve a blanco");
    }
}
