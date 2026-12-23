//! API HTTP + SSE + estáticos de `dist/`. Mismas rutas y respuestas que el server Express.

use crate::auto_mode::{AutoModes, Mode};
use crate::config::{self, DeviceConfig};
use crate::daylight_mode::DaylightStatus;
use crate::hub::Hub;
use crate::js;
use crate::lights::{LightManager, LightSnapshot};
use crate::party::PartyStatus;
use crate::qr;
use crate::schedule::{SchedulesStatus, Scheduler};
use crate::tuya::cloud::{self, CloudApi, Poll};
use crate::tuya::discovery::{Found, local_broadcasts};
use crate::weather::{self, Attribution, WEATHER_ATTRIBUTION};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{FromRequest, Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use futures::future::join_all;
use futures::stream::{self, Stream};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

pub struct App {
    pub manager: Arc<LightManager>,
    pub modes: AutoModes,
    pub schedules: Arc<Scheduler>,
    pub hub: Hub,
    pub port: u16,
}

type AppState = State<Arc<App>>;

const POWER_CODES: [&str; 4] = ["switch_led", "switch", "led_switch", "switch_1"];

/// ¿El comando es sólo prender/apagar?
fn only_power(values: &Map<String, Value>) -> bool {
    !values.is_empty() && values.keys().all(|k| POWER_CODES.contains(&k.as_str()))
}

/// `res.json(x)`.
fn json<T: Serialize + ?Sized>(data: &T) -> Response {
    let mut res = js::stringify(data).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

fn error(status: StatusCode, msg: impl std::fmt::Display) -> Response {
    let mut res = json(&json!({ "error": msg.to_string() }));
    *res.status_mut() = status;
    res
}

/// El body como lo deja `express.json()`: si no es JSON queda vacío (`Null`).
pub struct Body(pub Value);

impl<S: Send + Sync> FromRequest<S> for Body {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let is_json = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("json"));
        let bytes = Bytes::from_request(req, state).await.map_err(IntoResponse::into_response)?;
        if !is_json || bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Body(Value::Null));
        }
        serde_json::from_slice(&bytes).map(Body).map_err(|_| error(StatusCode::BAD_REQUEST, "JSON inválido"))
    }
}

impl Body {
    fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// `req.body?.values ?? {}`.
    fn values(&self) -> Map<String, Value> {
        self.get("values").and_then(Value::as_object).cloned().unwrap_or_default()
    }

    /// `Number(req.body?.transitionMs ?? 0)`.
    fn transition_ms(&self) -> f64 {
        js::nullish(self.get("transitionMs")).map_or(0.0, |v| js::number(Some(v)))
    }
}

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/api/events", get(events))
        .route("/api/status", get(status))
        .route("/api/devices", get(devices))
        .route("/api/devices/{id}", patch(device_rename))
        .route("/api/devices/{id}/set", post(device_set))
        .route("/api/devices/{id}/refresh", post(device_refresh))
        .route("/api/all/set", post(all_set))
        .route("/api/party", get(party_status).patch(party_update))
        .route("/api/party/start", post(party_start))
        .route("/api/party/stop", post(party_stop))
        .route("/api/daylight", get(daylight_status).patch(daylight_update))
        .route("/api/daylight/preview", get(daylight_preview))
        .route("/api/daylight/start", post(daylight_start))
        .route("/api/daylight/stop", post(daylight_stop))
        .route("/api/daylight/weather/refresh", post(weather_refresh))
        .route("/api/places", get(places))
        .route("/api/schedules", get(schedules_status).post(schedule_create))
        .route("/api/schedules/{id}", patch(schedule_update).delete(schedule_delete))
        .route("/api/schedules/try", post(schedule_try))
        .route("/api/setup/qr", post(setup_qr))
        .route("/api/setup/poll", get(setup_poll))
        .route("/api/setup/sync", post(setup_sync))
        .route("/api/setup/manual", post(setup_manual))
        .with_state(app);
    // Front buildeado: archivos de dist/ y, para cualquier otra ruta, index.html (SPA).
    // Siempre montado: ServeDir mira el disco en cada pedido (sin dist/ da 404). Decidirlo una sola
    // vez al arrancar dejó al server del LaunchAgent 8 días sin web porque al bootear no vio dist/.
    let dist = config::dist_dir();
    let index = ServeFile::new(dist.join("index.html"));
    api.fallback_service(ServeDir::new(dist).fallback(index))
}

// ---- SSE ----

fn sse(event: &'static str, data: String) -> Event {
    Event::default().event(event).data(data)
}

fn full_state(app: &App) -> [Event; 4] {
    [
        sse("snapshot", js::stringify(&app.manager.snapshots())),
        sse("party", js::stringify(&app.modes.party.status())),
        sse("daylight", js::stringify(&app.modes.daylight.status())),
        sse("schedules", js::stringify(&app.schedules.status())),
    ]
}

async fn events(State(app): AppState) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = app.hub.subscribe();
    let pending: VecDeque<Event> = full_state(&app).into();
    let stream = stream::unfold((rx, app, pending), |(mut rx, app, mut pending)| async move {
        loop {
            if let Some(event) = pending.pop_front() {
                return Some((Ok(event), (rx, app, pending)));
            }
            match rx.recv().await {
                Ok(e) => return Some((Ok(sse(e.event, e.data.to_string())), (rx, app, pending))),
                // Un cliente lento se perdió eventos: se le manda todo de nuevo.
                Err(RecvError::Lagged(_)) => pending.extend(full_state(&app)),
                Err(RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(25)).text("ping"))
}

// ---- estado / control ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    configured: bool,
    session: bool,
    host_ips: Vec<String>,
    port: u16,
    party: PartyStatus,
    daylight: DaylightStatus,
    schedules: SchedulesStatus,
    weather_attribution: Attribution,
    discovered: Vec<Found>,
    devices: Vec<LightSnapshot>,
}

async fn status(State(app): AppState) -> Response {
    let devices = app.manager.snapshots();
    json(&Status {
        configured: devices.iter().any(|d| d.has_key),
        session: config::has_session(),
        host_ips: local_broadcasts().into_iter().map(|(ip, _)| ip.to_string()).collect(),
        port: app.port,
        party: app.modes.party.status(),
        daylight: app.modes.daylight.status(),
        schedules: app.schedules.status(),
        weather_attribution: WEATHER_ATTRIBUTION,
        discovered: app.manager.discovery.found(),
        devices,
    })
}

async fn devices(State(app): AppState) -> Response {
    json(&app.manager.snapshots())
}

async fn device_set(State(app): AppState, Path(id): Path<String>, body: Body) -> Response {
    let Some(light) = app.manager.get(&id) else { return error(StatusCode::NOT_FOUND, "no existe") };
    let values = body.values();
    // Prender o apagar no cancela un modo automático: seguís queriendo que se ajuste sola.
    // Tocar color, brillo o temperatura sí es tomar el control.
    if !only_power(&values) {
        app.modes.stop_others(None, false).await;
    }
    match light.set(&values, body.transition_ms()).await {
        Ok(()) => json(&light.snapshot()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn device_refresh(State(app): AppState, Path(id): Path<String>) -> Response {
    let Some(light) = app.manager.get(&id) else { return error(StatusCode::NOT_FOUND, "no existe") };
    match light.refresh().await {
        Ok(()) => json(&light.snapshot()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn all_set(State(app): AppState, body: Body) -> Response {
    let values = body.values();
    let transition_ms = body.transition_ms();
    if !only_power(&values) {
        app.modes.stop_others(None, false).await;
    }
    let results = join_all(app.manager.all().iter().map(|l| l.set(&values, transition_ms))).await;
    json(&json!({ "ok": results.iter().filter(|r| r.is_ok()).count(), "total": results.len() }))
}

async fn device_rename(State(app): AppState, Path(id): Path<String>, body: Body) -> Response {
    let mut list = config::load_devices();
    let Some(device) = list.iter_mut().find(|d| d.id == id) else { return error(StatusCode::NOT_FOUND, "no existe") };
    if let Some(Value::String(name)) = body.get("name") {
        device.name = name.clone();
    }
    let name = device.name.clone();
    config::save_devices(&list);
    if let Some(light) = app.manager.get(&id) {
        light.rename(&name);
    }
    json(&json!({ "ok": true }))
}

// ---- modo fiesta ----

async fn party_status(State(app): AppState) -> Response {
    json(&app.modes.party.status())
}

async fn party_start(State(app): AppState, body: Body) -> Response {
    app.modes.stop_others(Some(Mode::Party), false).await;
    app.modes.party.start(body.get("config"));
    json(&app.modes.party.status())
}

async fn party_stop(State(app): AppState, body: Body) -> Response {
    // Sin `restore` vale lo configurado; con `restore: null`, como en JS, no restaura.
    app.modes.party.stop(body.get("restore").map(js::truthy)).await;
    json(&app.modes.party.status())
}

async fn party_update(State(app): AppState, body: Body) -> Response {
    app.modes.party.update(&body.0);
    json(&app.modes.party.status())
}

// ---- luz natural ----

async fn daylight_status(State(app): AppState) -> Response {
    json(&app.modes.daylight.status())
}

async fn daylight_preview(State(app): AppState, Query(query): Query<HashMap<String, String>>) -> Response {
    // Un step que no es número da NaN y una curva vacía, igual que antes.
    let step = query.get("step").map_or(15.0, |s| js::string_to_number(s)).clamp(5.0, 60.0);
    json(&json!({ "points": app.modes.daylight.preview(step, 24.0), "attribution": WEATHER_ATTRIBUTION }))
}

async fn daylight_start(State(app): AppState, body: Body) -> Response {
    app.modes.stop_others(Some(Mode::Daylight), false).await;
    app.modes.daylight.start(body.get("config"));
    json(&app.modes.daylight.status())
}

async fn daylight_stop(State(app): AppState) -> Response {
    app.modes.daylight.stop();
    json(&app.modes.daylight.status())
}

async fn daylight_update(State(app): AppState, body: Body) -> Response {
    app.modes.daylight.update(&body.0);
    json(&app.modes.daylight.status())
}

async fn weather_refresh(State(app): AppState) -> Response {
    app.modes.daylight.refresh_weather(true).await;
    json(&app.modes.daylight.status())
}

async fn places(Query(query): Query<HashMap<String, String>>) -> Response {
    match weather::search_places(query.get("q").map_or("", String::as_str)).await {
        Ok(results) => json(&json!({ "results": results })),
        Err(e) => error(StatusCode::BAD_GATEWAY, e),
    }
}

// ---- horarios ----

async fn schedules_status(State(app): AppState) -> Response {
    json(&app.schedules.status())
}

async fn schedule_create(State(app): AppState, body: Body) -> Response {
    app.schedules.create(&body.0);
    json(&app.schedules.status())
}

async fn schedule_update(State(app): AppState, Path(id): Path<String>, body: Body) -> Response {
    match app.schedules.update(&id, &body.0) {
        Some(_) => json(&app.schedules.status()),
        None => error(StatusCode::NOT_FOUND, "no existe"),
    }
}

async fn schedule_delete(State(app): AppState, Path(id): Path<String>) -> Response {
    if app.schedules.delete(&id) { json(&app.schedules.status()) } else { error(StatusCode::NOT_FOUND, "no existe") }
}

async fn schedule_try(State(app): AppState, body: Body) -> Response {
    json(&app.schedules.try_now(&body.0).await)
}

// ---- setup por QR (Smart Life) ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupDevice {
    id: String,
    name: String,
    has_key: bool,
}

fn setup_devices(list: &[DeviceConfig]) -> Vec<SetupDevice> {
    list.iter().map(|d| SetupDevice { id: d.id.clone(), name: d.name.clone(), has_key: !d.key.is_empty() }).collect()
}

async fn setup_qr(body: Body) -> Response {
    let user_code = js::nullish(body.get("userCode")).map(js::string).unwrap_or_default();
    let user_code = user_code.trim();
    if user_code.is_empty() {
        return error(StatusCode::BAD_REQUEST, "falta userCode");
    }
    let token = match cloud::request_qr_token(user_code).await {
        Ok(token) => token,
        Err(e) => {
            let mut res = json(&json!({ "error": e.message, "code": e.code }));
            *res.status_mut() = StatusCode::BAD_REQUEST;
            return res;
        }
    };
    let text = format!("tuyaSmart--qrLogin?token={token}");
    match qr::data_url(&text, 320, 1) {
        Ok(qr_data_url) => json(&json!({ "token": token, "text": text, "qrDataUrl": qr_data_url })),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

/// Baja dispositivos y keys con la sesión guardada; conserva nombres e IPs locales.
async fn sync_from_cloud(app: &App) -> Result<Vec<DeviceConfig>, String> {
    let session = config::load_session().ok_or("sin sesión cloud")?;
    let api = CloudApi::new(session, config::save_session);
    let fresh = api.fetch_all_devices().await.map_err(|e| e.message)?;
    let current: HashMap<String, DeviceConfig> = config::load_devices().into_iter().map(|d| (d.id.clone(), d)).collect();
    let merged: Vec<DeviceConfig> = fresh
        .into_iter()
        .map(|mut d| {
            let prev = current.get(&d.id);
            d.ip = prev.and_then(|p| p.ip.clone());
            if let Some(name) = prev.map(|p| p.name.clone()).filter(|n| !n.is_empty()) {
                d.name = name;
            }
            d
        })
        .collect();
    config::save_devices(&merged);
    app.manager.load(merged.clone());
    Ok(merged)
}

async fn setup_poll(State(app): AppState, Query(query): Query<HashMap<String, String>>) -> Response {
    let token = query.get("token").cloned().unwrap_or_default();
    let user_code = query.get("userCode").cloned().unwrap_or_default();
    if token.is_empty() || user_code.is_empty() {
        return error(StatusCode::BAD_REQUEST, "faltan token/userCode");
    }
    match cloud::poll_login(&token, &user_code).await {
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Ok(Poll::Pending { code, msg }) => {
            let mut out = Map::new();
            out.insert("status".into(), "pending".into());
            if let Some(code) = code {
                out.insert("code".into(), code);
            }
            if let Some(msg) = msg {
                out.insert("msg".into(), msg);
            }
            json(&out)
        }
        Ok(Poll::Ok(result)) => {
            config::save_session(&cloud::session_from_login(&user_code, &result));
            match sync_from_cloud(&app).await {
                Ok(devices) => json(&json!({ "status": "ok", "devices": setup_devices(&devices) })),
                Err(e) => json(&json!({ "status": "ok", "devices": [], "syncError": e })),
            }
        }
    }
}

async fn setup_sync(State(app): AppState) -> Response {
    match sync_from_cloud(&app).await {
        Ok(devices) => json(&json!({ "devices": setup_devices(&devices) })),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn setup_manual(State(app): AppState, body: Body) -> Response {
    let list = match body.get("devices") {
        Some(Value::Array(list)) if !list.is_empty() => list.clone(),
        _ => return error(StatusCode::BAD_REQUEST, "devices vacío"),
    };
    let mut current: IndexMap<String, DeviceConfig> = config::load_devices().into_iter().map(|d| (d.id.clone(), d)).collect();
    for d in &list {
        let text = |k: &str| js::nullish(d.get(k)).map(js::string);
        let id = text("id").unwrap_or_default();
        let prev = current.get(&id);
        let device = DeviceConfig {
            key: text("key").unwrap_or_default(),
            name: text("name").or_else(|| prev.map(|p| p.name.clone())).unwrap_or_else(|| id.clone()),
            version: text("version")
                .or_else(|| prev.map(|p| p.version.clone()))
                .or_else(|| app.manager.discovery.get(&id).map(|f| f.version))
                .unwrap_or_else(|| "3.5".into()),
            ip: prev.and_then(|p| p.ip.clone()),
            dps: prev.map(|p| p.dps.clone()).unwrap_or_default(),
            functions: prev.map(|p| p.functions.clone()).unwrap_or_default(),
            id: id.clone(),
            ..Default::default()
        };
        current.insert(id, device);
    }
    let merged: Vec<DeviceConfig> = current.into_values().collect();
    config::save_devices(&merged);
    app.manager.load(merged.clone());
    json(&json!({ "devices": setup_devices(&merged) }))
}
