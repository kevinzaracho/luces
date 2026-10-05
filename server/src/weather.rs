//! Clima desde Open-Meteo (sin API key, uso no comercial).
//! Cachea en memoria, sobrevive a errores devolviendo el último dato bueno y
//! redondea las coordenadas a 2 decimales (~1 km) antes de salir a internet.

use crate::js;
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
const GEOCODE_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
const TTL_MS: f64 = 15.0 * 60_000.0;
const RETRY_MS: f64 = 60_000.0;
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin1: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HourlyPoint {
    /// Epoch en milisegundos (se pide unixtime: el ISO "local ingenuo" de Open-Meteo se parsea mal).
    pub time: f64,
    pub temperature: Option<f64>,
    pub cloud_cover: Option<f64>,
    pub weather_code: Option<f64>,
    pub precipitation_probability: Option<f64>,
    /// Irradiancia global horizontal (W/m²) y la que habría sin atmósfera: su cociente delata las nubes.
    pub shortwave: Option<f64>,
    pub terrestrial: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyPoint {
    pub date: f64,
    pub weather_code: Option<f64>,
    pub temp_max: Option<f64>,
    pub temp_min: Option<f64>,
    pub sunrise: f64,
    pub sunset: f64,
    pub uv_index_max: Option<f64>,
    pub precipitation_probability_max: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherPlace {
    #[serde(flatten)]
    pub place: Place,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone_abbreviation: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Current {
    pub time: f64,
    pub temperature: f64,
    pub apparent_temperature: f64,
    pub cloud_cover: f64,
    pub weather_code: f64,
    pub is_day: bool,
    pub precipitation: f64,
    pub humidity: f64,
    pub wind_speed: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherSnapshot {
    pub fetched_at: f64,
    pub place: WeatherPlace,
    pub current: Current,
    pub hourly: Vec<HourlyPoint>,
    pub daily: Vec<DailyPoint>,
}

/// Los datos son CC-BY 4.0: hay que atribuirlos.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Attribution {
    pub text: &'static str,
    pub url: &'static str,
}

pub const WEATHER_ATTRIBUTION: Attribution = Attribution { text: "Datos del clima por Open-Meteo.com", url: "https://open-meteo.com/" };

fn round2(n: f64) -> f64 {
    js::round(n * 100.0) / 100.0
}

fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().timeout(TIMEOUT).user_agent("luces/0.1 (uso personal)").build().expect("cliente HTTP"))
}

async fn get_json(url: &str) -> Result<Value, String> {
    let res = http().get(url).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Open-Meteo respondió {}", res.status().as_u16()));
    }
    let json: Value = res.json().await.map_err(|e| e.to_string())?;
    if js::truthy_opt(json.get("error")) {
        return Err(json.get("reason").and_then(Value::as_str).unwrap_or("error de Open-Meteo").to_string());
    }
    Ok(json)
}

fn text(v: Option<&Value>) -> Option<String> {
    js::nullish(v).map(js::string)
}

pub async fn search_places(query: &str) -> Result<Vec<Place>, String> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let url = format!("{GEOCODE_URL}?name={}&count=6&language=es&format=json", js::encode_uri_component(q));
    let json = get_json(&url).await?;
    let results = json.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(results
        .iter()
        .map(|r| Place {
            name: text(r.get("name")).unwrap_or_default(),
            latitude: round2(js::number(r.get("latitude"))),
            longitude: round2(js::number(r.get("longitude"))),
            timezone: text(r.get("timezone")).unwrap_or_default(),
            country: text(r.get("country")),
            admin1: text(r.get("admin1")),
        })
        .collect())
}

/// Un valor de una serie (`array[i]`), `None` si es null o no está.
fn at(series: Option<&Value>, i: usize) -> Option<f64> {
    js::nullish(series?.get(i)).map(|v| js::number(Some(v)))
}

pub async fn fetch_weather(place: &Place) -> Result<WeatherSnapshot, String> {
    let params = [
        ("latitude", js::num_string(round2(place.latitude))),
        ("longitude", js::num_string(round2(place.longitude))),
        (
            "current",
            "temperature_2m,apparent_temperature,cloud_cover,weather_code,is_day,precipitation,relative_humidity_2m,wind_speed_10m".into(),
        ),
        ("hourly", "temperature_2m,cloud_cover,weather_code,precipitation_probability,shortwave_radiation,terrestrial_radiation".into()),
        ("daily", "weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max".into()),
        ("timezone", "auto".into()),
        ("forecast_days", "3".into()),
        ("timeformat", "unixtime".into()),
    ];
    let query: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", js::form_urlencode(v))).collect();
    let r = get_json(&format!("{FORECAST_URL}?{}", query.join("&"))).await?;
    let unexpected = || "respuesta inesperada de Open-Meteo".to_string();

    let c = r.get("current").filter(|c| c.is_object()).ok_or_else(unexpected)?;
    let num = |k: &str| js::number(c.get(k));
    let hourly = r.get("hourly").ok_or_else(unexpected)?;
    let daily = r.get("daily").ok_or_else(unexpected)?;
    let series = |block: &Value, k: &str| block.get(k).cloned();
    let times = |block: &Value| block.get("time").and_then(Value::as_array).cloned().unwrap_or_default();

    let (h_temp, h_cloud, h_code) = (series(hourly, "temperature_2m"), series(hourly, "cloud_cover"), series(hourly, "weather_code"));
    let (h_prec, h_sw, h_terr) =
        (series(hourly, "precipitation_probability"), series(hourly, "shortwave_radiation"), series(hourly, "terrestrial_radiation"));
    let hourly_points = times(hourly)
        .iter()
        .enumerate()
        .map(|(i, time)| HourlyPoint {
            time: js::number(Some(time)) * 1000.0,
            temperature: at(h_temp.as_ref(), i),
            cloud_cover: at(h_cloud.as_ref(), i),
            weather_code: at(h_code.as_ref(), i),
            precipitation_probability: at(h_prec.as_ref(), i),
            shortwave: at(h_sw.as_ref(), i),
            terrestrial: at(h_terr.as_ref(), i),
        })
        .collect();

    let (d_code, d_max, d_min) = (series(daily, "weather_code"), series(daily, "temperature_2m_max"), series(daily, "temperature_2m_min"));
    let (d_rise, d_set, d_uv, d_prec) =
        (series(daily, "sunrise"), series(daily, "sunset"), series(daily, "uv_index_max"), series(daily, "precipitation_probability_max"));
    let daily_points = times(daily)
        .iter()
        .enumerate()
        .map(|(i, date)| DailyPoint {
            date: js::number(Some(date)) * 1000.0,
            weather_code: at(d_code.as_ref(), i),
            temp_max: at(d_max.as_ref(), i),
            temp_min: at(d_min.as_ref(), i),
            sunrise: at(d_rise.as_ref(), i).unwrap_or(0.0) * 1000.0,
            sunset: at(d_set.as_ref(), i).unwrap_or(0.0) * 1000.0,
            uv_index_max: at(d_uv.as_ref(), i),
            precipitation_probability_max: at(d_prec.as_ref(), i),
        })
        .collect();

    Ok(WeatherSnapshot {
        fetched_at: js::now_ms(),
        place: WeatherPlace {
            place: Place {
                latitude: round2(place.latitude),
                longitude: round2(place.longitude),
                timezone: text(r.get("timezone")).unwrap_or_else(|| place.timezone.clone()),
                ..place.clone()
            },
            elevation: js::nullish(r.get("elevation")).map(|v| js::number(Some(v))),
            utc_offset_seconds: js::nullish(r.get("utc_offset_seconds")).map(|v| js::number(Some(v))),
            timezone_abbreviation: text(r.get("timezone_abbreviation")),
        },
        current: Current {
            time: num("time") * 1000.0,
            temperature: num("temperature_2m"),
            apparent_temperature: num("apparent_temperature"),
            cloud_cover: num("cloud_cover"),
            weather_code: num("weather_code"),
            is_day: num("is_day") == 1.0,
            precipitation: num("precipitation"),
            humidity: num("relative_humidity_2m"),
            wind_speed: num("wind_speed_10m"),
        },
        hourly: hourly_points,
        daily: daily_points,
    })
}

struct CacheMeta {
    key: String,
    next_retry: f64,
    last_error: Option<String>,
}

/// Caché con TTL: si la red falla devuelve el último dato bueno y reintenta más tarde.
pub struct WeatherCache {
    snapshot: Mutex<Option<Arc<WeatherSnapshot>>>,
    meta: Mutex<CacheMeta>,
    /// Un solo pedido a la vez: el que llega mientras otro está en vuelo espera su resultado.
    inflight: tokio::sync::Mutex<()>,
}

impl Default for WeatherCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WeatherCache {
    pub fn new() -> Self {
        Self {
            snapshot: Mutex::new(None),
            meta: Mutex::new(CacheMeta { key: String::new(), next_retry: 0.0, last_error: None }),
            inflight: tokio::sync::Mutex::new(()),
        }
    }

    pub fn cached(&self) -> Option<Arc<WeatherSnapshot>> {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn last_error(&self) -> Option<String> {
        self.meta.lock().unwrap().last_error.clone()
    }

    fn stale(&self) -> bool {
        self.cached().is_none_or(|s| js::now_ms() - s.fetched_at > TTL_MS)
    }

    pub fn invalidate(&self) {
        *self.snapshot.lock().unwrap() = None;
        self.meta.lock().unwrap().next_retry = 0.0;
    }

    pub async fn get(&self, place: &Place, force: bool) -> Option<Arc<WeatherSnapshot>> {
        let key = format!("{},{}", js::num_string(round2(place.latitude)), js::num_string(round2(place.longitude)));
        {
            let mut meta = self.meta.lock().unwrap();
            if key != meta.key {
                meta.key = key.clone();
                meta.next_retry = 0.0;
                *self.snapshot.lock().unwrap() = None;
            }
        }
        if !force && !self.stale() {
            return self.cached();
        }
        let asked_at = js::now_ms();
        let _turn = self.inflight.lock().await;
        // Mientras esperábamos, otro pedido pudo haber traído el dato.
        if let Some(s) = self.cached()
            && (s.fetched_at >= asked_at || (!force && !self.stale()))
        {
            return Some(s);
        }
        if !force && js::now_ms() < self.meta.lock().unwrap().next_retry {
            return self.cached();
        }
        let result = fetch_weather(place).await;
        let mut meta = self.meta.lock().unwrap();
        if meta.key != key {
            return self.cached(); // cambió el lugar en el medio: este dato ya no sirve
        }
        match result {
            Ok(snapshot) => {
                let snapshot = Arc::new(snapshot);
                *self.snapshot.lock().unwrap() = Some(snapshot.clone());
                meta.last_error = None;
                meta.next_retry = 0.0;
                Some(snapshot)
            }
            Err(e) => {
                meta.last_error = Some(e);
                meta.next_retry = js::now_ms() + RETRY_MS;
                self.cached() // puede ser None la primera vez
            }
        }
    }
}

/// Nubosidad interpolada entre las horas del pronóstico. El porcentaje crudo salta de golpe
/// (25 → 75 en un paso) y eso se ve como un tirón en las luces.
pub fn cloud_at(snapshot: &WeatherSnapshot, at_ms: f64) -> Option<f64> {
    let h = &snapshot.hourly;
    // null cuenta como 0, igual que en la aritmética de JS
    let cc = |p: &HourlyPoint| p.cloud_cover.unwrap_or(0.0);
    let first = h.first()?;
    let last = h.last()?;
    if at_ms <= first.time {
        return Some(cc(first) / 100.0);
    }
    if at_ms >= last.time {
        return Some(cc(last) / 100.0);
    }
    for i in 1..h.len() {
        if at_ms <= h[i].time {
            let (a, b) = (&h[i - 1], &h[i]);
            let t = (at_ms - a.time) / (b.time - a.time);
            let v = (cc(a) + (cc(b) - cc(a)) * t) / 100.0;
            return Some(if v.is_nan() { 0.0 } else { v });
        }
    }
    Some(cc(last) / 100.0)
}

/// Irradiancia global horizontal interpolada (W/m²), o `None` si no vino.
pub fn shortwave_at(snapshot: &WeatherSnapshot, at_ms: f64) -> Option<f64> {
    let h: Vec<(f64, f64)> = snapshot.hourly.iter().filter_map(|p| p.shortwave.map(|sw| (p.time, sw))).collect();
    if h.len() < 2 {
        return None;
    }
    let (first, last) = (h[0], h[h.len() - 1]);
    if at_ms <= first.0 {
        return Some(first.1);
    }
    if at_ms >= last.0 {
        return Some(last.1);
    }
    for i in 1..h.len() {
        if at_ms <= h[i].0 {
            let (a, b) = (h[i - 1], h[i]);
            let t = (at_ms - a.0) / (b.0 - a.0);
            return Some(a.1 + (b.1 - a.1) * t);
        }
    }
    Some(last.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(points: &[(f64, Option<f64>, Option<f64>)]) -> WeatherSnapshot {
        WeatherSnapshot {
            fetched_at: 0.0,
            place: WeatherPlace {
                place: Place { name: "x".into(), latitude: 0.0, longitude: 0.0, timezone: "UTC".into(), country: None, admin1: None },
                elevation: None,
                utc_offset_seconds: None,
                timezone_abbreviation: None,
            },
            current: Current {
                time: 0.0,
                temperature: 0.0,
                apparent_temperature: 0.0,
                cloud_cover: 40.0,
                weather_code: 0.0,
                is_day: true,
                precipitation: 0.0,
                humidity: 0.0,
                wind_speed: 0.0,
            },
            hourly: points
                .iter()
                .map(|&(time, cloud_cover, shortwave)| HourlyPoint {
                    time,
                    temperature: None,
                    cloud_cover,
                    weather_code: None,
                    precipitation_probability: None,
                    shortwave,
                    terrestrial: None,
                })
                .collect(),
            daily: Vec::new(),
        }
    }

    #[test]
    fn interpola_nubes_y_radiacion_entre_horas() {
        let h = 3_600_000.0;
        let s = snapshot(&[
            (0.0, Some(20.0), Some(0.0)),
            (h, Some(80.0), None),
            (2.0 * h, Some(50.0), Some(300.0)),
            (3.0 * h, None, Some(500.0)),
        ]);
        assert_eq!(cloud_at(&s, -1.0), Some(0.2));
        assert_eq!(cloud_at(&s, 0.5 * h), Some(0.5));
        assert_eq!(cloud_at(&s, 2.5 * h), Some(0.25)); // null cuenta como 0
        assert_eq!(cloud_at(&s, 99.0 * h), Some(0.0));
        assert_eq!(shortwave_at(&s, h), Some(150.0)); // salta el null
        assert_eq!(shortwave_at(&s, 99.0 * h), Some(500.0));
        assert_eq!(cloud_at(&snapshot(&[]), 0.0), None);
        assert_eq!(shortwave_at(&snapshot(&[(0.0, None, Some(1.0))]), 0.0), None);
    }

    #[test]
    fn el_snapshot_sale_con_los_nombres_del_front() {
        let json = js::stringify(&snapshot(&[(1000.0, Some(10.0), None)]));
        assert!(json.contains(r#""fetchedAt":0"#));
        assert!(json.contains(r#""place":{"name":"x","latitude":0,"longitude":0,"timezone":"UTC"}"#));
        assert!(json.contains(r#""cloudCover":10,"weatherCode":null,"precipitationProbability":null,"shortwave":null"#));
    }
}
