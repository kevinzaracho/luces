//! Rutas y archivos de configuración (`config/*.json`).
//!
//! Los JSON se escriben igual que los escribía el server Node (`JSON.stringify(x, null, 2)`),
//! así que se puede ir y volver entre versiones sin tocar nada.

use crate::js;
use crate::model::daylight::{self, BRIGHTNESS_AMBIENTE, DAYLIGHT_CONFIG_VERSION, DaylightConfig};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Raíz del proyecto: `LUCES_ROOT` si está definida; si no, la carpeta que contiene `server/`.
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| match std::env::var_os("LUCES_ROOT") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or_default(),
    })
}

pub fn config_dir() -> PathBuf {
    // Los tests nunca tocan la config de verdad.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("luces-test-{}", std::process::id())).join("config");
    }
    root().join("config")
}

pub fn dist_dir() -> PathBuf {
    root().join("dist")
}

/// Deserializa como texto cualquier escalar (lo que haría `String(x)`); `null` queda vacío.
fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Null => String::new(),
        v => js::string(&v),
    })
}

fn lenient_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Null => None,
        v => Some(js::string(&v)),
    })
}

fn lenient_string_map<'de, D: Deserializer<'de>>(d: D) -> Result<IndexMap<String, String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Object(m) => m.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, js::string(&v))).collect(),
        _ => IndexMap::new(),
    })
}

fn lenient_functions<'de, D: Deserializer<'de>>(d: D) -> Result<IndexMap<String, FunctionSpec>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Object(m) => m.into_iter().filter_map(|(k, v)| serde_json::from_value::<FunctionSpec>(v).ok().map(|f| (k, f))).collect(),
        _ => IndexMap::new(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FunctionSpec {
    #[serde(rename = "type", default, deserialize_with = "lenient_string")]
    pub kind: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub values: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceConfig {
    #[serde(default, deserialize_with = "lenient_string")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub key: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub version: String,
    #[serde(default, deserialize_with = "lenient_opt_string", skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    #[serde(default, deserialize_with = "lenient_opt_string", skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    #[serde(default, deserialize_with = "lenient_opt_string", skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(default, deserialize_with = "lenient_opt_string", skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// dpId -> code (ej: "20" -> "switch_led")
    #[serde(default, deserialize_with = "lenient_string_map")]
    pub dps: IndexMap<String, String>,
    /// code -> spec (type + values JSON)
    #[serde(default, deserialize_with = "lenient_functions")]
    pub functions: IndexMap<String, FunctionSpec>,
    /// Última IP conocida: respaldo por si en alguna red no llegan los broadcasts UDP.
    #[serde(default, deserialize_with = "lenient_opt_string", skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// Campos que no conocemos: se conservan tal cual.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenInfo {
    #[serde(default)]
    pub t: f64,
    #[serde(default, deserialize_with = "lenient_string")]
    pub uid: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub access_token: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub refresh_token: String,
    #[serde(default)]
    pub expire_time: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSession {
    #[serde(default, deserialize_with = "lenient_string")]
    pub user_code: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub terminal_id: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub endpoint: String,
    pub token: TokenInfo,
}

fn read_json(file: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            crate::hub::log(format!("{} ilegible, se ignora: {e}", file.display()));
            None
        }
    }
}

/// Escribe `JSON.stringify(data, null, 2) + '\n'`, de forma atómica (temporal + rename).
fn write_json<T: Serialize + ?Sized>(file: &Path, data: &T) {
    let result = (|| {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, js::stringify_pretty(data) + "\n")?;
        std::fs::rename(&tmp, file)
    })();
    if let Err(e) = result {
        crate::hub::log(format!("no pude guardar {}: {e}", file.display()));
    }
}

fn devices_file() -> PathBuf {
    config_dir().join("devices.json")
}

pub fn load_devices() -> Vec<DeviceConfig> {
    let Some(Value::Object(mut file)) = read_json(&devices_file()) else { return Vec::new() };
    let Some(Value::Array(list)) = file.remove("devices") else { return Vec::new() };
    list.into_iter()
        .filter_map(|d| match serde_json::from_value::<DeviceConfig>(d) {
            Ok(d) => Some(d),
            Err(e) => {
                crate::hub::log(format!("devices.json: entrada ignorada ({e})"));
                None
            }
        })
        .collect()
}

pub fn save_devices(devices: &[DeviceConfig]) {
    #[derive(Serialize)]
    struct File<'a> {
        devices: &'a [DeviceConfig],
    }
    write_json(&devices_file(), &File { devices });
}

/// Guarda la última IP conocida de una luz si cambió.
pub fn remember_ip(id: &str, ip: &str) {
    let mut list = load_devices();
    if let Some(d) = list.iter_mut().find(|d| d.id == id)
        && d.ip.as_deref() != Some(ip)
    {
        d.ip = Some(ip.to_string());
        save_devices(&list);
    }
}

fn session_file() -> PathBuf {
    config_dir().join("session.json")
}

pub fn load_session() -> Option<CloudSession> {
    serde_json::from_value(read_json(&session_file())?).ok()
}

/// `Boolean(sessionStore.load())`: hay un session.json legible (sin loguear: se consulta seguido).
pub fn has_session() -> bool {
    std::fs::read_to_string(session_file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).is_some_and(|v| js::truthy(&v))
}

pub fn save_session(session: &CloudSession) {
    write_json(&session_file(), session);
}

// ---------------------------------------------------------------------------
// Modo activo
// ---------------------------------------------------------------------------

/// Qué modo automático quedó corriendo, para retomarlo si el server se reinicia. La fiesta no
/// se retoma: es para un rato.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Modes {
    #[serde(default)]
    pub daylight: bool,
}

fn modes_file() -> PathBuf {
    config_dir().join("modes.json")
}

pub fn load_modes() -> Modes {
    read_json(&modes_file()).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

pub fn save_modes(modes: &Modes) {
    write_json(&modes_file(), modes);
}

// ---------------------------------------------------------------------------
// Horarios
// ---------------------------------------------------------------------------

fn schedules_file() -> PathBuf {
    config_dir().join("schedules.json")
}

pub fn load_schedules() -> Vec<crate::schedule::Schedule> {
    let Some(Value::Object(mut file)) = read_json(&schedules_file()) else { return Vec::new() };
    let Some(Value::Array(list)) = file.remove("schedules") else { return Vec::new() };
    let base = crate::schedule::Schedule::default();
    list.iter().map(|v| crate::schedule::sanitize_schedule(v, &base)).filter(|s| !s.id.is_empty()).collect()
}

pub fn save_schedules(schedules: &[crate::schedule::Schedule]) {
    #[derive(Serialize)]
    struct File<'a> {
        schedules: &'a [crate::schedule::Schedule],
    }
    write_json(&schedules_file(), &File { schedules });
}

// ---------------------------------------------------------------------------
// Modo fiesta
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HueMode {
    Random,
    Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaletteOrder {
    Cycle,
    Shuffle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyConfig {
    pub interval_ms: f64,
    pub hue_mode: HueMode,
    pub min_hue_distance: f64,
    pub palette: Vec<f64>,
    pub palette_order: PaletteOrder,
    pub per_light: bool,
    pub fade: bool,
    pub brightness: f64,
    pub saturation: f64,
    pub restore_on_stop: bool,
}

impl Default for PartyConfig {
    fn default() -> Self {
        Self {
            interval_ms: 500.0,
            hue_mode: HueMode::Random,
            min_hue_distance: 70.0,
            palette: vec![0.0, 55.0, 120.0, 200.0, 275.0, 320.0],
            palette_order: PaletteOrder::Cycle,
            per_light: true,
            fade: false,
            brightness: 100.0,
            saturation: 100.0,
            restore_on_stop: true,
        }
    }
}

fn party_file() -> PathBuf {
    config_dir().join("party.json")
}

/// Lo guardado encima de los valores por defecto (y saneado, por si el archivo se editó a mano).
pub fn load_party() -> PartyConfig {
    let base = PartyConfig::default();
    match read_json(&party_file()) {
        Some(stored @ Value::Object(_)) => crate::party::sanitize_party(&stored, &base),
        _ => base,
    }
}

pub fn save_party(cfg: &PartyConfig) {
    write_json(&party_file(), cfg);
}

// ---------------------------------------------------------------------------
// Luz natural
// ---------------------------------------------------------------------------

fn daylight_file() -> PathBuf {
    config_dir().join("daylight.json")
}

pub fn load_daylight() -> DaylightConfig {
    let base = daylight::default_daylight();
    let Some(Value::Object(stored)) = read_json(&daylight_file()) else { return base };
    let mut merged = match js::to_value(&base) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    let version = js::nullish(stored.get("version")).map_or(1.0, |v| js::number(Some(v)));
    merged.extend(stored);
    // La v1 seguía la luz de afuera hasta dejar el ambiente a oscuras y usaba modo color para
    // colores casi blancos (que en estos focos salen violeta). Se re-aplican esos valores.
    if version < 2.0 {
        let p = BRIGHTNESS_AMBIENTE;
        merged.insert("minBrightness".into(), p.min_brightness.into());
        merged.insert("nightBrightness".into(), p.night_brightness.into());
        merged.insert("luxMin".into(), p.lux_min.into());
        merged.insert("luxMax".into(), p.lux_max.into());
        merged.insert("nightLux".into(), p.night_lux.into());
        merged.insert("version".into(), DAYLIGHT_CONFIG_VERSION.into());
        merged.insert("extendedColour".into(), false.into());
        merged.insert("nightCct".into(), base.night_cct.into());
    }
    crate::daylight_mode::sanitize_daylight(&Value::Object(merged), &base)
}

pub fn save_daylight(cfg: &DaylightConfig) {
    write_json(&daylight_file(), cfg);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El ejemplo que se copia para cargar las luces a mano tiene que seguir siendo válido.
    #[test]
    fn el_ejemplo_de_devices_json_se_puede_usar() {
        let example = read_json(&root().join("config/devices.example.json")).expect("config/devices.example.json");
        let devices: Vec<DeviceConfig> = serde_json::from_value(example["devices"].clone()).unwrap();
        assert!(!devices.is_empty());
        for d in &devices {
            assert!(!d.id.is_empty() && !d.name.is_empty());
            assert_eq!(d.key.len(), 16, "las local keys tienen 16 caracteres");
            assert!(crate::tuya::protocol::Version::parse(&d.version).is_some());
            assert!(d.extra.is_empty(), "campos desconocidos: {:?}", d.extra);
        }
    }

    #[test]
    fn lee_devices_json_tolerando_tipos_raros() {
        let d: DeviceConfig = serde_json::from_value(serde_json::json!({
            "id": "abc", "name": "luz", "key": "0123456789abcdef", "version": 3.5,
            "productId": null, "dps": {"20": "switch_led", "21": null}, "functions": {"switch_led": {"type": "Boolean", "values": "{}"}},
            "algoNuevo": [1, 2]
        }))
        .unwrap();
        assert_eq!(d.version, "3.5");
        assert_eq!(d.product_id, None);
        assert_eq!(d.dps.len(), 1);
        assert_eq!(d.functions["switch_led"].kind, "Boolean");
        assert_eq!(d.extra["algoNuevo"], serde_json::json!([1, 2]));
        // y se vuelve a escribir con los campos desconocidos y sin los vacíos
        let out = js::stringify(&d);
        assert!(out.contains(r#""algoNuevo":[1,2]"#));
        assert!(!out.contains("productId"));
    }

    #[test]
    fn el_modo_activo_se_guarda_aparte() {
        assert!(config_dir().starts_with(std::env::temp_dir()), "los tests no tocan config/ de verdad");
        save_modes(&Modes { daylight: true });
        assert!(load_modes().daylight);
        save_modes(&Modes { daylight: false });
        assert!(!load_modes().daylight);
    }

    #[test]
    fn escribe_igual_que_json_stringify() {
        let cfg = PartyConfig::default();
        let text = js::stringify_pretty(&cfg);
        assert!(text.starts_with("{\n  \"intervalMs\": 500,\n  \"hueMode\": \"random\""));
        assert!(text.contains("\"palette\": [\n    0,\n    55,"));
    }
}
