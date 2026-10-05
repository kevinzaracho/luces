//! Port mínimo de tuya-device-sharing-sdk (la API "Smart Life sharing" que usa
//! Home Assistant). Login por QR con la app Smart Life, sin cuenta de developer.
//! Devuelve local_key + mapeo dpId->code de cada dispositivo.

use super::protocol::{gcm_decrypt, gcm_encrypt, hex, hmac_sha256, md5};
use crate::config::{CloudSession, DeviceConfig, FunctionSpec, TokenInfo};
use crate::js;
use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use indexmap::IndexMap;
use serde_json::{Map, Value};
use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

pub const CLIENT_ID: &str = "HA_3y9q4ak7g4ephrvke";
pub const SCHEMA: &str = "haauthorize";
const LOGIN_HOST: &str = "https://apigw.iotbing.com";
const NONCE_CHARS: &[u8] = b"ABCDEFGHJKMNPQRSTWXYZabcdefhijkmnprstwxyz2345678";

#[derive(Debug)]
pub struct CloudError {
    /// El código que devolvió la API (texto o número), si lo hubo.
    pub code: Option<Value>,
    pub message: String,
}

impl CloudError {
    fn api(code: Option<&Value>, msg: String) -> Self {
        let code = js::nullish(code).cloned().unwrap_or_else(|| Value::from("?"));
        Self { message: format!("{msg} (code {})", js::string(&code)), code: Some(code) }
    }

    fn other(message: impl Into<String>) -> Self {
        Self { code: None, message: message.into() }
    }
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<reqwest::Error> for CloudError {
    fn from(e: reqwest::Error) -> Self {
        Self::other(e.to_string())
    }
}

fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(30)).build().expect("cliente HTTP"))
}

fn text(v: Option<&Value>) -> Option<String> {
    js::nullish(v).map(js::string)
}

pub async fn request_qr_token(user_code: &str) -> Result<String, CloudError> {
    let url = format!(
        "{LOGIN_HOST}/v1.0/m/life/home-assistant/qrcode/tokens?clientid={CLIENT_ID}&usercode={}&schema={SCHEMA}",
        js::encode_uri_component(user_code)
    );
    let json: Value = http().post(url).send().await?.json().await?;
    if !js::truthy_opt(json.get("success")) {
        return Err(CloudError::api(json.get("code"), text(json.get("msg")).unwrap_or_else(|| "error pidiendo QR".into())));
    }
    text(json.get("result").and_then(|r| r.get("qrcode"))).ok_or_else(|| CloudError::other("la respuesta no trae el QR"))
}

pub enum Poll {
    /// El usuario aceptó: datos del login (tokens, endpoint, terminal_id).
    Ok(Map<String, Value>),
    /// Todavía no escaneó el QR.
    Pending { code: Option<Value>, msg: Option<Value> },
}

pub async fn poll_login(token: &str, user_code: &str) -> Result<Poll, CloudError> {
    let url = format!(
        "{LOGIN_HOST}/v1.0/m/life/home-assistant/qrcode/tokens/{token}?clientid={CLIENT_ID}&usercode={}",
        js::encode_uri_component(user_code)
    );
    let json: Value = http().get(url).send().await?.json().await?;
    if js::truthy_opt(json.get("success")) {
        let mut result = json.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
        let t = js::nullish(json.get("t")).cloned().unwrap_or_else(|| Value::from(js::now_ms()));
        result.insert("t".into(), t);
        return Ok(Poll::Ok(result));
    }
    Ok(Poll::Pending { code: json.get("code").cloned(), msg: json.get("msg").cloned() })
}

pub fn session_from_login(user_code: &str, r: &Map<String, Value>) -> CloudSession {
    let s = |k: &str| text(r.get(k)).unwrap_or_default();
    CloudSession {
        user_code: user_code.to_string(),
        terminal_id: s("terminal_id"),
        endpoint: s("endpoint"),
        token: TokenInfo {
            t: js::number(r.get("t")),
            uid: s("uid"),
            access_token: s("access_token"),
            refresh_token: s("refresh_token"),
            expire_time: js::number(r.get("expire_time")),
        },
    }
}

fn random_nonce() -> [u8; 12] {
    let mut out = [0u8; 12];
    for b in &mut out {
        *b = NONCE_CHARS[rand::random_range(0..NONCE_CHARS.len())];
    }
    out
}

fn b64() -> &'static base64::engine::GeneralPurpose {
    &base64::engine::general_purpose::STANDARD
}

/// AES-GCM con el `secret` de la request: base64(nonce) + base64(cifrado + tag).
pub fn gcm_encrypt_b64(plain: &str, secret: &str, nonce: [u8; 12]) -> String {
    let (mut ct, tag) = gcm_encrypt(secret.as_bytes(), &nonce, &[], plain.as_bytes());
    ct.extend_from_slice(&tag);
    b64().encode(nonce) + &b64().encode(ct)
}

pub fn gcm_decrypt_b64(data: &str, secret: &str) -> Option<String> {
    // Node es tolerante con el padding de base64; acá también.
    let lenient = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true),
    );
    let raw = lenient.decode(data.trim()).ok()?;
    if raw.len() < 28 {
        return None;
    }
    let plain = gcm_decrypt(secret.as_bytes(), &raw[..12], &[], &raw[12..raw.len() - 16], &raw[raw.len() - 16..])?;
    String::from_utf8(plain).ok()
}

/// Claves de una request: `hashKey = md5(rid + refresh_token)` y el secreto AES derivado.
pub fn request_keys(rid: &str, refresh_token: &str) -> (String, String) {
    let hash_key = hex(&md5(format!("{rid}{refresh_token}").as_bytes()));
    let secret = hex(&hmac_sha256(rid.as_bytes(), hash_key.as_bytes()))[..16].to_string();
    (hash_key, secret)
}

/// Lo que se firma: los headers presentes en orden fijo, más query y body cifrados.
pub fn sign_string(headers: &[(&str, String)], query_enc: &str, body_enc: &str) -> String {
    let parts: Vec<String> = headers.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}")).collect();
    parts.join("||") + query_enc + body_enc
}

pub struct CloudApi {
    session: tokio::sync::Mutex<CloudSession>,
    on_token: Box<dyn Fn(&CloudSession) + Send + Sync>,
}

impl CloudApi {
    pub fn new(session: CloudSession, on_token: impl Fn(&CloudSession) + Send + Sync + 'static) -> Self {
        Self { session: tokio::sync::Mutex::new(session), on_token: Box::new(on_token) }
    }

    /// Tokens vigentes; si están por vencer, los renueva primero.
    async fn tokens(&self) -> Result<(String, String, String), CloudError> {
        let mut session = self.session.lock().await;
        let expires_at = session.token.t + session.token.expire_time * 1000.0;
        // Escrito así para que un dato corrupto (NaN) también fuerce la renovación.
        let still_valid = expires_at - 60_000.0 > js::now_ms();
        if !still_valid {
            let path = format!("/v1.0/m/token/{}", session.token.refresh_token);
            let r =
                self.send(&session.endpoint, &session.token.refresh_token, &session.token.access_token, "GET", &path, None, None).await?;
            let res = r.get("result").cloned().unwrap_or(Value::Null);
            session.token = TokenInfo {
                t: js::nullish(r.get("t")).map_or_else(js::now_ms, |t| js::number(Some(t))),
                expire_time: js::number(res.get("expireTime")),
                uid: text(res.get("uid")).unwrap_or_default(),
                access_token: text(res.get("accessToken")).unwrap_or_default(),
                refresh_token: text(res.get("refreshToken")).unwrap_or_default(),
            };
            (self.on_token)(&session);
        }
        Ok((session.endpoint.clone(), session.token.refresh_token.clone(), session.token.access_token.clone()))
    }

    #[allow(clippy::too_many_arguments)]
    async fn send(
        &self,
        endpoint: &str,
        refresh_token: &str,
        access_token: &str,
        method: &str,
        path: &str,
        params: Option<&Map<String, Value>>,
        body: Option<&Map<String, Value>>,
    ) -> Result<Value, CloudError> {
        let rid = uuid::Uuid::new_v4().to_string();
        let (hash_key, secret) = request_keys(&rid, refresh_token);

        let mut url = format!("{endpoint}{path}");
        let mut query_enc = String::new();
        if let Some(params) = params.filter(|p| !p.is_empty()) {
            query_enc = gcm_encrypt_b64(&js::stringify(params), &secret, random_nonce());
            url.push_str(&format!("?encdata={}", js::form_urlencode(&query_enc)));
        }
        let mut body_enc = String::new();
        let mut body_json = None;
        if let Some(body) = body.filter(|b| !b.is_empty()) {
            body_enc = gcm_encrypt_b64(&js::stringify(body), &secret, random_nonce());
            body_json = Some(serde_json::json!({ "encdata": body_enc }).to_string());
        }

        let headers = [
            ("X-appKey", CLIENT_ID.to_string()),
            ("X-requestId", rid.clone()),
            ("X-sid", String::new()),
            ("X-time", js::num_string(js::now_ms())),
            ("X-token", access_token.to_string()),
        ];
        let sign = hex(&hmac_sha256(hash_key.as_bytes(), sign_string(&headers, &query_enc, &body_enc).as_bytes()));

        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| CloudError::other(e.to_string()))?;
        let mut req = http().request(method, &url);
        for (k, v) in &headers {
            if *k != "X-token" || !v.is_empty() {
                req = req.header(*k, v);
            }
        }
        req = req.header("X-sign", sign);
        if let Some(body) = body_json {
            req = req.header("Content-Type", "application/json").body(body);
        }

        let res = req.send().await?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            return Err(CloudError { code: Some(status.into()), message: format!("HTTP {status} en {path}") });
        }
        let mut json: Value = res.json().await?;
        if !js::truthy_opt(json.get("success")) {
            return Err(CloudError::api(json.get("code"), text(json.get("msg")).unwrap_or_else(|| format!("error en {path}"))));
        }
        if let Some(Value::String(enc)) = json.get("result")
            && !enc.is_empty()
        {
            let plain =
                gcm_decrypt_b64(enc, &secret).ok_or_else(|| CloudError::other(format!("no pude descifrar la respuesta de {path}")))?;
            json["result"] = serde_json::from_str(&plain).unwrap_or(Value::String(plain));
        }
        Ok(json)
    }

    async fn get(&self, path: &str, params: Option<&Map<String, Value>>) -> Result<Value, CloudError> {
        let (endpoint, refresh_token, access_token) = self.tokens().await?;
        let mut r = self.send(&endpoint, &refresh_token, &access_token, "GET", path, params, None).await?;
        Ok(r["result"].take())
    }

    /// Casas del usuario. La API de dispositivos espera el ownerId (grupo) como homeId, no el id.
    pub async fn list_homes(&self) -> Result<Vec<String>, CloudError> {
        let result = self.get("/v1.0/m/life/users/homes", None).await?;
        Ok(result
            .as_array()
            .map(|homes| homes.iter().filter_map(|h| text(h.get("ownerId")).or_else(|| text(h.get("id")))).collect())
            .unwrap_or_default())
    }

    pub async fn list_home_devices(&self, home_id: &str) -> Result<Vec<Value>, CloudError> {
        let mut params = Map::new();
        params.insert("homeId".into(), home_id.into());
        match self.get("/v1.0/m/life/ha/home/devices", Some(&params)).await? {
            Value::Array(list) => Ok(list),
            Value::Null => Ok(Vec::new()),
            _ => Err(CloudError::other("respuesta inesperada al listar dispositivos")),
        }
    }

    pub async fn device_dp_map(&self, dev_id: &str) -> Result<IndexMap<String, String>, CloudError> {
        let result = self.get(&format!("/v1.0/m/life/devices/{dev_id}/status"), None).await?;
        let mut map = IndexMap::new();
        for rel in result.get("dpStatusRelationDTOS").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(dp), Some(code)) = (text(rel.get("dpId")), text(rel.get("statusCode"))) {
                map.insert(dp, code);
            }
        }
        js::js_order(&mut map);
        Ok(map)
    }

    pub async fn device_functions(&self, dev_id: &str) -> Result<IndexMap<String, FunctionSpec>, CloudError> {
        let result = self.get(&format!("/v1.1/m/life/{dev_id}/specifications"), None).await?;
        let mut out = IndexMap::new();
        let list = |k: &str| result.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        for f in list("status").into_iter().chain(list("functions")) {
            if let Some(code) = text(f.get("code")) {
                out.insert(
                    code,
                    FunctionSpec { kind: text(f.get("type")).unwrap_or_default(), values: text(f.get("values")).unwrap_or_default() },
                );
            }
        }
        Ok(out)
    }

    /// Trae todos los dispositivos de todas las casas con local_key y mapeo de DPs.
    pub async fn fetch_all_devices(&self) -> Result<Vec<DeviceConfig>, CloudError> {
        let mut out = Vec::new();
        for home in self.list_homes().await? {
            for d in self.list_home_devices(&home).await? {
                let id = text(d.get("id")).unwrap_or_default();
                let (dps, functions) = tokio::join!(self.device_dp_map(&id), self.device_functions(&id));
                out.push(DeviceConfig {
                    name: text(d.get("name")).unwrap_or_default(),
                    key: text(d.get("local_key")).unwrap_or_default(),
                    version: "3.5".into(),
                    product_id: text(d.get("product_id")),
                    product_name: text(d.get("product_name")),
                    uuid: text(d.get("uuid")),
                    category: text(d.get("category")),
                    dps: dps.unwrap_or_default(),
                    functions: functions.unwrap_or_default(),
                    id,
                    ..Default::default()
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_y_descifra_como_la_api() {
        let enc = gcm_encrypt_b64(r#"{"homeId":"1"}"#, "0123456789abcdef", *b"ABCDEFGHJKMN");
        assert!(enc.starts_with("QUJDREVGR0hKS01O")); // base64 del nonce
        assert_eq!(gcm_decrypt_b64(&enc, "0123456789abcdef").as_deref(), Some(r#"{"homeId":"1"}"#));
        assert_eq!(gcm_decrypt_b64(&enc, "otra-clave-12345"), None);
    }

    #[test]
    fn el_nonce_usa_el_alfabeto_de_la_sdk() {
        assert!(random_nonce().iter().all(|b| NONCE_CHARS.contains(b)));
    }

    #[test]
    fn los_errores_de_la_api_llevan_el_codigo() {
        let e = CloudError::api(Some(&Value::from(1106)), "permission deny".into());
        assert_eq!(e.message, "permission deny (code 1106)");
        assert_eq!(CloudError::api(None, "x".into()).message, "x (code ?)");
    }
}
