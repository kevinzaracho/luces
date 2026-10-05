//! Modo fiesta: un loop en el server que cambia el tono de cada luz cada N ms.

use crate::config::{self, HueMode, PaletteOrder, PartyConfig};
use crate::hub::{Hub, log};
use crate::js;
use crate::lights::LightManager;
use crate::model::colour::{ColourVersion, Hsv, encode_colour};
use futures::future::join_all;
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

const MIN_INTERVAL_MS: f64 = 200.0;
const MAX_INTERVAL_MS: f64 = 10_000.0;
const RESTORE_CODES: [&str; 9] = [
    "switch_led",
    "switch",
    "work_mode",
    "bright_value_v2",
    "bright_value",
    "temp_value_v2",
    "temp_value",
    "colour_data_v2",
    "colour_data",
];

/// `typeof v === 'number' && Number.isFinite(v) ? clamp(Math.round(v)) : fallback`.
fn int_in(v: Option<&Value>, lo: f64, hi: f64, fallback: f64) -> f64 {
    js::finite_number(v).map_or(fallback, |v| js::round(v).max(lo).min(hi))
}

pub fn sanitize_party(input: &Value, base: &PartyConfig) -> PartyConfig {
    let mut c = match js::to_value(base) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    if let Value::Object(input) = input {
        c.extend(input.clone());
    }
    let d = PartyConfig::default();
    let palette = match c.get("palette") {
        Some(Value::Array(list)) => {
            let mut out: Vec<f64> = Vec::new();
            for h in list {
                let h = int_in(Some(h), 0.0, 359.0, 0.0);
                if !out.contains(&h) {
                    out.push(h);
                }
            }
            out.truncate(24);
            out
        }
        _ => d.palette.clone(),
    };
    PartyConfig {
        interval_ms: int_in(c.get("intervalMs"), MIN_INTERVAL_MS, MAX_INTERVAL_MS, d.interval_ms),
        hue_mode: if c.get("hueMode").and_then(Value::as_str) == Some("palette") { HueMode::Palette } else { HueMode::Random },
        min_hue_distance: int_in(c.get("minHueDistance"), 10.0, 180.0, d.min_hue_distance),
        palette,
        palette_order: if c.get("paletteOrder").and_then(Value::as_str) == Some("shuffle") {
            PaletteOrder::Shuffle
        } else {
            PaletteOrder::Cycle
        },
        per_light: js::truthy_opt(c.get("perLight")),
        fade: js::truthy_opt(c.get("fade")),
        brightness: int_in(c.get("brightness"), 1.0, 100.0, 100.0),
        saturation: int_in(c.get("saturation"), 0.0, 100.0, 100.0),
        restore_on_stop: js::truthy_opt(c.get("restoreOnStop")),
    }
}

fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % 360.0;
    if d > 180.0 { 360.0 - d } else { d }
}

#[derive(Clone, Debug, Serialize)]
pub struct PartyStatus {
    pub running: bool,
    pub config: PartyConfig,
}

struct PartyState {
    config: PartyConfig,
    running: bool,
    timer: Option<JoinHandle<()>>,
    last_hue: HashMap<String, f64>,
    palette_idx: usize,
    /// Estado de cada luz antes de arrancar, para dejarlas como estaban.
    saved: IndexMap<String, Map<String, Value>>,
}

impl PartyState {
    fn pick_hue(&mut self, id: &str, group_hue: Option<f64>) -> f64 {
        if let Some(h) = group_hue {
            return h;
        }
        let c = &self.config;
        let last = self.last_hue.get(id).copied();
        if c.hue_mode == HueMode::Palette && !c.palette.is_empty() {
            if c.palette_order == PaletteOrder::Shuffle {
                let options: Vec<f64> = match last {
                    Some(last) if c.palette.len() > 1 => c.palette.iter().copied().filter(|&h| h != last).collect(),
                    _ => c.palette.clone(),
                };
                let options = if options.is_empty() { &c.palette } else { &options };
                return options[rand::random_range(0..options.len())];
            }
            let idx = self.palette_idx % c.palette.len();
            self.palette_idx += 1;
            return c.palette[idx];
        }
        let Some(last) = last else { return (rand::random::<f64>() * 360.0).floor() };
        // uniforme dentro del arco permitido (a más de min_hue_distance del anterior)
        let arc = 360.0 - 2.0 * c.min_hue_distance;
        let h = (last + c.min_hue_distance + rand::random::<f64>() * arc.max(1.0)) % 360.0;
        js::round(if hue_distance(h, last) < c.min_hue_distance { (last + 180.0) % 360.0 } else { h })
    }
}

pub struct Party {
    manager: Arc<LightManager>,
    hub: Hub,
    state: Mutex<PartyState>,
}

impl Party {
    pub const NAME: &'static str = "fiesta";

    pub fn new(manager: Arc<LightManager>, hub: Hub) -> Arc<Self> {
        Arc::new(Self {
            manager,
            hub,
            state: Mutex::new(PartyState {
                config: config::load_party(),
                running: false,
                timer: None,
                last_hue: HashMap::new(),
                palette_idx: 0,
                saved: IndexMap::new(),
            }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PartyState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> PartyStatus {
        let st = self.lock();
        PartyStatus { running: st.running, config: st.config.clone() }
    }

    pub fn running(&self) -> bool {
        self.lock().running
    }

    fn emit_change(&self) {
        self.hub.emit_with("party", || self.status());
    }

    pub fn update(&self, input: &Value) -> PartyConfig {
        let config = {
            let mut st = self.lock();
            st.config = sanitize_party(input, &st.config);
            config::save_party(&st.config);
            if st.running && st.config.palette.is_empty() {
                st.config.hue_mode = HueMode::Random;
            }
            st.config.clone()
        };
        self.emit_change();
        config
    }

    pub fn start(self: &Arc<Self>, input: Option<&Value>) {
        if let Some(input) = input.filter(|v| js::truthy(v)) {
            self.update(input);
        }
        let (interval, hue_mode) = {
            let mut st = self.lock();
            if st.running {
                return;
            }
            st.running = true;
            st.saved.clear();
            for light in self.manager.all() {
                if !light.is_online() {
                    continue;
                }
                let state = light.state();
                let snap: Map<String, Value> =
                    RESTORE_CODES.iter().filter_map(|&code| state.get(code).map(|v| (code.to_string(), v.clone()))).collect();
                st.saved.insert(light.id.clone(), snap);
            }
            st.last_hue.clear();
            st.palette_idx = 0;
            (st.config.interval_ms, st.config.hue_mode)
        };
        self.emit_change();
        let mode = if hue_mode == HueMode::Palette { "palette" } else { "random" };
        log(format!("fiesta: arranca (cada {} ms, {mode})", js::num_string(interval)));
        let me = self.clone();
        let task = tokio::spawn(async move {
            let mut first = true;
            while let Some(interval) = me.tick(first) {
                first = false;
                tokio::time::sleep(Duration::from_secs_f64(interval.max(0.0) / 1000.0)).await;
            }
        });
        self.lock().timer = Some(task);
    }

    /// `restore`: `None` usa lo configurado.
    pub async fn stop(&self, restore: Option<bool>) {
        let (saved, restore) = {
            let mut st = self.lock();
            if !st.running {
                return;
            }
            st.running = false;
            if let Some(task) = st.timer.take() {
                task.abort();
            }
            (st.saved.clone(), restore.unwrap_or(st.config.restore_on_stop))
        };
        self.emit_change();
        log("fiesta: termina");
        if restore {
            let mut jobs = Vec::new();
            for (id, snap) in &saved {
                let Some(light) = self.manager.get(id) else { continue };
                if !light.is_online() || snap.is_empty() {
                    continue;
                }
                // El bulb toma el último DP del paquete como modo: si va colour_data junto con
                // work_mode=white queda en colour. Se manda solo lo que aplica al modo guardado.
                let white = snap.get("work_mode").and_then(Value::as_str) != Some("colour");
                let values: Map<String, Value> = snap
                    .iter()
                    .filter(|(code, _)| {
                        if white {
                            !code.starts_with("colour_data")
                        } else {
                            !code.starts_with("bright_value") && !code.starts_with("temp_value")
                        }
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                jobs.push(light.set(&values, 0.0));
            }
            join_all(jobs).await;
        }
        self.lock().saved.clear();
    }

    /// Una vuelta: un tono nuevo para cada luz. Devuelve cuánto esperar hasta la próxima,
    /// o `None` si el modo ya no corre.
    fn tick(&self, first: bool) -> Option<f64> {
        let (jobs, fade_ms, interval) = {
            let mut st = self.lock();
            if !st.running {
                return None;
            }
            let c = st.config.clone();
            let group_hue = if c.per_light {
                None
            } else {
                let h = st.pick_hue("__all__", None);
                st.last_hue.insert("__all__".into(), h);
                Some(h)
            };
            let fade_ms = if c.fade { js::round(c.interval_ms * 0.85).max(0.0) } else { 0.0 };
            let mut jobs = Vec::new();
            for light in self.manager.all().into_iter().filter(|l| l.is_online()) {
                let hue = st.pick_hue(&light.id, group_hue);
                st.last_hue.insert(light.id.clone(), hue);
                let state = light.state();
                let v2 = light.dp_map().get("24").map(String::as_str) == Some("colour_data_v2") || state.contains_key("colour_data_v2");
                let (code, version) = if v2 { ("colour_data_v2", ColourVersion::V2) } else { ("colour_data", ColourVersion::V1) };
                let mut values = Map::new();
                values.insert(code.into(), encode_colour(version, Hsv { h: hue, s: c.saturation / 100.0, v: c.brightness / 100.0 }).into());
                if first || state.get("work_mode").and_then(Value::as_str) != Some("colour") {
                    values.insert("work_mode".into(), "colour".into());
                }
                if first || !js::truthy_opt(state.get("switch_led")) {
                    values.insert("switch_led".into(), true.into());
                }
                jobs.push((light, values));
            }
            (jobs, fade_ms, c.interval_ms)
        };
        for (light, values) in jobs {
            let job = light.set(&values, if first { 0.0 } else { fade_ms });
            tokio::spawn(async move {
                if let Err(e) = job.await {
                    log(format!("fiesta {}: {e}", light.name()));
                }
            });
        }
        Some(interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sanea_la_config() {
        let base = PartyConfig::default();
        let c = sanitize_party(
            &json!({ "intervalMs": 50, "palette": [10, 10, 400, -5, 20.5, "x"], "hueMode": "palette", "perLight": 0 }),
            &base,
        );
        assert_eq!(c.interval_ms, 200.0);
        assert_eq!(c.palette, [10.0, 359.0, 0.0, 21.0]);
        assert_eq!(c.hue_mode, HueMode::Palette);
        assert!(!c.per_light);
        assert_eq!(sanitize_party(&json!({ "intervalMs": -2.5 }), &base).interval_ms, 200.0);
        assert_eq!(sanitize_party(&json!({ "palette": "nope" }), &base).palette, base.palette);
    }

    #[test]
    fn el_tono_al_azar_salta_al_menos_la_distancia_minima() {
        let mut st = PartyState {
            config: PartyConfig { min_hue_distance: 70.0, ..Default::default() },
            running: true,
            timer: None,
            last_hue: HashMap::new(),
            palette_idx: 0,
            saved: IndexMap::new(),
        };
        let mut last = st.pick_hue("a", None);
        for _ in 0..500 {
            st.last_hue.insert("a".into(), last);
            let h = st.pick_hue("a", None);
            assert!(hue_distance(h, last) >= 69.5, "{last} → {h}");
            assert!((0.0..=360.0).contains(&h)); // 360 puede salir del redondeo; el encode lo pasa a 0
            last = h;
        }
    }

    #[test]
    fn la_paleta_en_orden_cicla_y_mezclada_no_repite() {
        let mut st = PartyState {
            config: PartyConfig { hue_mode: HueMode::Palette, palette: vec![0.0, 120.0, 240.0], ..Default::default() },
            running: true,
            timer: None,
            last_hue: HashMap::new(),
            palette_idx: 0,
            saved: IndexMap::new(),
        };
        let seq: Vec<f64> = (0..4).map(|_| st.pick_hue("a", None)).collect();
        assert_eq!(seq, [0.0, 120.0, 240.0, 0.0]);
        st.config.palette_order = PaletteOrder::Shuffle;
        st.last_hue.insert("a".into(), 120.0);
        for _ in 0..50 {
            assert_ne!(st.pick_hue("a", None), 120.0);
        }
    }
}
