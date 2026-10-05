//! Protocolo local de Tuya: armado y lectura de paquetes, cifrado y derivación de claves.
//!
//! Dos formatos de paquete:
//!  - 55AA (3.1, 3.3, 3.4): `prefijo seq cmd largo [retcode] payload crc|hmac sufijo`.
//!    3.1 manda casi todo en claro, 3.3 cifra con AES-128-ECB y 3.4 además firma con HMAC.
//!  - 6699 (3.5): `prefijo 0000 seq cmd largo iv payload tag sufijo`, AES-128-GCM con el
//!    encabezado como AAD.
//!
//! 3.4 y 3.5 negocian una clave de sesión al conectar (comandos 0x03/0x04/0x05).
//! El comportamiento replica a `tuyapi`, que es lo que usaba el server en Node; los tests
//! comparan byte a byte contra vectores generados con esa librería.

use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt};
use aes_gcm::aead::{Nonce, Tag};
use aes_gcm::{AeadInOut, Aes128Gcm, KeyInit};
use base64::Engine;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use serde_json::{Map, Value};

pub const PREFIX_55AA: [u8; 4] = [0, 0, 0x55, 0xaa];
pub const SUFFIX_55AA: [u8; 4] = [0, 0, 0xaa, 0x55];
pub const PREFIX_6699: [u8; 4] = [0, 0, 0x66, 0x99];
pub const SUFFIX_6699: [u8; 4] = [0, 0, 0x99, 0x66];

/// Comandos (ver `lan_protocol.h` del SDK de Tuya).
pub mod cmd {
    pub const SESS_KEY_NEG_START: u32 = 0x03;
    pub const SESS_KEY_NEG_RES: u32 = 0x04;
    pub const SESS_KEY_NEG_FINISH: u32 = 0x05;
    pub const CONTROL: u32 = 0x07;
    pub const STATUS: u32 = 0x08;
    pub const HEART_BEAT: u32 = 0x09;
    pub const DP_QUERY: u32 = 0x0a;
    pub const CONTROL_NEW: u32 = 0x0d;
    pub const DP_QUERY_NEW: u32 = 0x10;
    pub const DP_REFRESH: u32 = 0x12;
    pub const REQ_DEVINFO: u32 = 0x25;
}

/// Un paquete que no puede ser de este protocolo (largo absurdo): se descarta lo leído.
const MAX_PACKET: usize = 1 << 20;

pub type Key = [u8; 16];

// ---------------------------------------------------------------------------
// Primitivas
// ---------------------------------------------------------------------------

pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&Md5::digest(data));
    out
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(key).expect("HMAC acepta claves de cualquier largo");
    mac.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// CRC-32 (IEEE), el de los paquetes 55AA.
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !data.iter().fold(!0u32, |crc, &b| (crc >> 8) ^ TABLE[((crc ^ u32::from(b)) & 0xff) as usize])
}

fn aes(key: &Key) -> Aes128 {
    Aes128::new_from_slice(key).expect("clave AES de 16 bytes")
}

/// AES-128-ECB sin padding (el largo tiene que ser múltiplo de 16).
pub fn ecb_encrypt(key: &Key, data: &[u8]) -> Vec<u8> {
    debug_assert!(data.len().is_multiple_of(16));
    let cipher = aes(key);
    let mut out = data.to_vec();
    for chunk in out.chunks_exact_mut(16) {
        let block = <&mut aes::Block>::try_from(chunk).expect("bloque de 16");
        cipher.encrypt_block(block);
    }
    out
}

pub fn ecb_decrypt(key: &Key, data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let cipher = aes(key);
    let mut out = data.to_vec();
    for chunk in out.chunks_exact_mut(16) {
        let block = <&mut aes::Block>::try_from(chunk).expect("bloque de 16");
        cipher.decrypt_block(block);
    }
    Some(out)
}

pub fn pkcs7_pad(data: &[u8]) -> Vec<u8> {
    let pad = 16 - (data.len() % 16);
    let mut out = data.to_vec();
    out.resize(data.len() + pad, pad as u8);
    out
}

/// Quita el padding PKCS#7 validándolo (como `decipher.final()` de Node).
pub fn pkcs7_unpad(mut data: Vec<u8>) -> Option<Vec<u8>> {
    let pad = *data.last()? as usize;
    if pad == 0 || pad > 16 || pad > data.len() || !data[data.len() - pad..].iter().all(|&b| b as usize == pad) {
        return None;
    }
    data.truncate(data.len() - pad);
    Some(data)
}

/// AES-128-GCM. Devuelve el texto cifrado y el tag por separado.
pub fn gcm_encrypt(key: &[u8], iv: &[u8], aad: &[u8], plain: &[u8]) -> (Vec<u8>, [u8; 16]) {
    let cipher = Aes128Gcm::new_from_slice(key).expect("clave AES de 16 bytes");
    let nonce = Nonce::<Aes128Gcm>::try_from(iv).expect("IV de 12 bytes");
    let mut buf = plain.to_vec();
    let tag = cipher.encrypt_inout_detached(&nonce, aad, buf.as_mut_slice().into()).expect("mensaje demasiado largo para GCM");
    let mut out = [0u8; 16];
    out.copy_from_slice(&tag);
    (buf, out)
}

pub fn gcm_decrypt(key: &[u8], iv: &[u8], aad: &[u8], ct: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let cipher = Aes128Gcm::new_from_slice(key).ok()?;
    let nonce = Nonce::<Aes128Gcm>::try_from(iv).ok()?;
    let tag = Tag::<Aes128Gcm>::try_from(tag).ok()?;
    let mut buf = ct.to_vec();
    cipher.decrypt_inout_detached(&nonce, aad, buf.as_mut_slice().into(), &tag).ok()?;
    Some(buf)
}

pub fn random_iv() -> [u8; 12] {
    let mut iv = [0u8; 12];
    rand::fill(&mut iv);
    iv
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

// ---------------------------------------------------------------------------
// Versiones y paquetes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    V31,
    /// También cubre 3.2, que se arma igual.
    V33,
    V34,
    V35,
}

impl Version {
    /// `""` vale 3.5, como hacía el server Node (`cfg.version || '3.5'`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "3.1" => Some(Self::V31),
            "3.2" | "3.3" => Some(Self::V33),
            "3.4" => Some(Self::V34),
            "" | "3.5" => Some(Self::V35),
            _ => None,
        }
    }

    /// 3.4 y 3.5 negocian una clave de sesión y usan los comandos "nuevos" (0x0d, 0x10).
    pub fn negotiates(self) -> bool {
        matches!(self, Self::V34 | Self::V35)
    }

    fn header(self) -> [u8; 15] {
        let tag: &[u8; 3] = match self {
            Self::V31 => b"3.1",
            Self::V33 => b"3.3",
            Self::V34 => b"3.4",
            Self::V35 => b"3.5",
        };
        let mut h = [0u8; 15];
        h[..3].copy_from_slice(tag);
        h
    }
}

/// Comandos que en 3.4/3.5 van sin el encabezado de versión adentro del payload.
fn bare_command(cmd: u32) -> bool {
    matches!(
        cmd,
        cmd::DP_QUERY | cmd::HEART_BEAT | cmd::DP_QUERY_NEW | cmd::SESS_KEY_NEG_START | cmd::SESS_KEY_NEG_FINISH | cmd::DP_REFRESH
    )
}

/// Un paquete leído, con el payload ya descifrado y sin encabezados.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub seq: u32,
    pub cmd: u32,
    pub retcode: Option<u32>,
    pub payload: Vec<u8>,
}

impl Frame {
    /// El payload como JSON, si lo es.
    pub fn json(&self) -> Option<Value> {
        if self.payload.is_empty() {
            return None;
        }
        serde_json::from_slice(&self.payload).ok()
    }
}

/// Los DPs que trae un mensaje: `p.dps ?? p.data.dps`.
pub fn extract_dps(v: &Value) -> Option<Map<String, Value>> {
    let dps = crate::js::nullish(v.get("dps")).or_else(|| crate::js::nullish(v.get("data")?.get("dps")))?;
    dps.as_object().cloned()
}

#[derive(Debug, PartialEq)]
pub enum FrameError {
    /// No se pudo descifrar o la firma no coincide: casi siempre, una key equivocada.
    Crypto,
    /// Basura en el stream: se descartó.
    Malformed,
}

/// Arma y lee paquetes de una conexión: versión + local key + (si la hay) clave de sesión.
#[derive(Clone, Copy, Debug)]
pub struct Codec {
    pub version: Version,
    pub local_key: Key,
    pub session_key: Option<Key>,
}

impl Codec {
    pub fn new(version: Version, local_key: Key) -> Self {
        Self { version, local_key, session_key: None }
    }

    /// La clave vigente: la de sesión una vez negociada.
    pub fn key(&self) -> &Key {
        self.session_key.as_ref().unwrap_or(&self.local_key)
    }

    /// Arma un paquete cliente → foco. `iv` sólo se usa en 3.5.
    pub fn encode(&self, seq: u32, cmd: u32, payload: &[u8], iv: [u8; 12]) -> Vec<u8> {
        match self.version {
            Version::V35 => {
                let mut p = Vec::with_capacity(payload.len() + 15);
                if !bare_command(cmd) {
                    p.extend_from_slice(&self.version.header());
                }
                p.extend_from_slice(payload);
                encode_6699(self.key(), seq, cmd, &p, iv)
            }
            Version::V34 => {
                let mut p = Vec::with_capacity(payload.len() + 31);
                if !bare_command(cmd) {
                    p.extend_from_slice(&self.version.header());
                }
                p.extend_from_slice(payload);
                let enc = ecb_encrypt(self.key(), &pkcs7_pad(&p));
                let mut buf = header_55aa(seq, cmd, enc.len() + 0x24);
                buf.extend_from_slice(&enc);
                let mac = hmac_sha256(self.key(), &buf);
                buf.extend_from_slice(&mac);
                buf.extend_from_slice(&SUFFIX_55AA);
                buf
            }
            Version::V33 => {
                let enc = ecb_encrypt(&self.local_key, &pkcs7_pad(payload));
                let mut p = Vec::with_capacity(enc.len() + 15);
                if cmd != cmd::DP_QUERY && cmd != cmd::DP_REFRESH {
                    p.extend_from_slice(&self.version.header());
                }
                p.extend_from_slice(&enc);
                finish_55aa_crc(seq, cmd, &p)
            }
            Version::V31 => {
                let p = if cmd == cmd::CONTROL || cmd == cmd::CONTROL_NEW {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(ecb_encrypt(&self.local_key, &pkcs7_pad(payload)));
                    let key = String::from_utf8_lossy(&self.local_key);
                    let sign = hex(&md5(format!("data={b64}||lpv=3.1||{key}").as_bytes()));
                    format!("3.1{}{b64}", &sign[8..24]).into_bytes()
                } else {
                    payload.to_vec()
                };
                finish_55aa_crc(seq, cmd, &p)
            }
        }
    }

    /// Saca del buffer el próximo paquete completo. `Ok(None)` si falta data.
    /// `from_device`: los paquetes del foco traen un código de retorno antes del payload.
    pub fn next_frame(&self, buf: &mut Vec<u8>, from_device: bool) -> Result<Option<Frame>, FrameError> {
        let prefix = if self.version == Version::V35 { PREFIX_6699 } else { PREFIX_55AA };
        // Resincroniza: descarta lo que haya antes del prefijo.
        match buf.windows(4).position(|w| w == prefix) {
            Some(0) => {}
            Some(at) => {
                buf.drain(..at);
            }
            None => {
                let keep = buf.len().min(3);
                buf.drain(..buf.len() - keep);
                return Ok(None);
            }
        }
        if self.version == Version::V35 { self.next_6699(buf, from_device) } else { self.next_55aa(buf, from_device) }
    }

    fn next_6699(&self, buf: &mut Vec<u8>, from_device: bool) -> Result<Option<Frame>, FrameError> {
        if buf.len() < 18 {
            return Ok(None);
        }
        let len = u32_at(buf, 14) as usize;
        if !(28..=MAX_PACKET).contains(&len) {
            buf.drain(..4);
            return Err(FrameError::Malformed);
        }
        let total = 18 + len + 4;
        if buf.len() < total {
            return Ok(None);
        }
        let packet: Vec<u8> = buf.drain(..total).collect();
        if packet[total - 4..] != SUFFIX_6699 {
            return Err(FrameError::Malformed);
        }
        let (seq, cmd) = (u32_at(&packet, 6), u32_at(&packet, 10));
        let iv = &packet[18..30];
        let ct = &packet[30..18 + len - 16];
        let tag = &packet[18 + len - 16..18 + len];
        let mut plain = gcm_decrypt(self.key(), iv, &packet[4..18], ct, tag).ok_or(FrameError::Crypto)?;
        // El foco antepone un código de retorno de 4 bytes (tuyapi siempre lo descarta).
        let mut retcode = None;
        if from_device && plain.len() >= 4 && !plain.starts_with(b"{") && !plain.starts_with(b"3.5") {
            retcode = Some(u32_at(&plain, 0));
            plain.drain(..4);
        }
        if plain.starts_with(b"3.5") && plain.len() >= 15 {
            plain.drain(..15);
        }
        Ok(Some(Frame { seq, cmd, retcode, payload: plain }))
    }

    fn next_55aa(&self, buf: &mut Vec<u8>, from_device: bool) -> Result<Option<Frame>, FrameError> {
        if buf.len() < 16 {
            return Ok(None);
        }
        let len = u32_at(buf, 12) as usize;
        let tail = if self.version == Version::V34 { 36 } else { 8 };
        if !(tail..=MAX_PACKET).contains(&len) {
            buf.drain(..4);
            return Err(FrameError::Malformed);
        }
        let total = 16 + len;
        if buf.len() < total {
            return Ok(None);
        }
        let packet: Vec<u8> = buf.drain(..total).collect();
        if packet[total - 4..] != SUFFIX_55AA {
            return Err(FrameError::Malformed);
        }
        let (seq, cmd) = (u32_at(&packet, 4), u32_at(&packet, 8));
        let body_end = total - tail;
        // Mismo criterio que tuyapi: si los 3 bytes altos son 0, es un código de retorno.
        let mut start = 16;
        let mut retcode = None;
        if from_device && body_end >= 20 && u32_at(&packet, 16) & 0xffff_ff00 == 0 {
            retcode = Some(u32_at(&packet, 16));
            start = 20;
        }
        let body = &packet[start..body_end];

        let payload = match self.version {
            Version::V34 => {
                if hmac_sha256(self.key(), &packet[..body_end]) != packet[body_end..total - 4] {
                    return Err(FrameError::Crypto);
                }
                if body.is_empty() {
                    Vec::new()
                } else {
                    let mut plain = ecb_decrypt(self.key(), body).ok_or(FrameError::Crypto)?;
                    // tuyapi quita el padding sin validarlo
                    let pad = *plain.last().unwrap_or(&0) as usize;
                    plain.truncate(plain.len().saturating_sub(pad));
                    if plain.starts_with(b"3.4") && plain.len() >= 15 {
                        plain.drain(..15);
                    }
                    plain
                }
            }
            Version::V33 | Version::V31 => {
                if crc32(&packet[..body_end]) != u32_at(&packet, body_end) {
                    return Err(FrameError::Malformed);
                }
                self.decrypt_pre34(body)
            }
            Version::V35 => unreachable!("3.5 usa paquetes 6699"),
        };
        Ok(Some(Frame { seq, cmd, retcode, payload }))
    }

    /// 3.1/3.3: el payload puede venir cifrado (con o sin encabezado de versión) o en claro.
    fn decrypt_pre34(&self, body: &[u8]) -> Vec<u8> {
        let key = &self.local_key;
        let decrypt = |data: &[u8]| ecb_decrypt(key, data).and_then(pkcs7_unpad);
        match self.version {
            Version::V31 if body.starts_with(b"3.1") && body.len() >= 19 => base64::engine::general_purpose::STANDARD
                .decode(&body[19..])
                .ok()
                .and_then(|data| decrypt(&data))
                .unwrap_or_else(|| body.to_vec()),
            _ => {
                let data = if (body.starts_with(b"3.3") || body.starts_with(b"3.2")) && body.len() >= 15 { &body[15..] } else { body };
                decrypt(data).unwrap_or_else(|| data.to_vec())
            }
        }
    }

    /// Arma un paquete foco → cliente (con código de retorno). Sólo lo usan los tests para
    /// simular una lámpara.
    #[cfg(test)]
    pub fn encode_from_device(&self, seq: u32, cmd: u32, payload: &[u8], iv: [u8; 12]) -> Vec<u8> {
        let mut p = vec![0u8; 4];
        p.extend_from_slice(payload);
        match self.version {
            Version::V35 => encode_6699(self.key(), seq, cmd, &p, iv),
            Version::V34 => {
                let enc = if payload.is_empty() { Vec::new() } else { ecb_encrypt(self.key(), &pkcs7_pad(payload)) };
                let mut buf = header_55aa(seq, cmd, 4 + enc.len() + 0x24);
                buf.extend_from_slice(&[0, 0, 0, 0]);
                buf.extend_from_slice(&enc);
                let mac = hmac_sha256(self.key(), &buf);
                buf.extend_from_slice(&mac);
                buf.extend_from_slice(&SUFFIX_55AA);
                buf
            }
            Version::V33 | Version::V31 => {
                let enc = if payload.is_empty() { Vec::new() } else { ecb_encrypt(&self.local_key, &pkcs7_pad(payload)) };
                let mut body = vec![0u8; 4];
                body.extend_from_slice(&enc);
                finish_55aa_crc(seq, cmd, &body)
            }
        }
    }
}

fn header_55aa(seq: u32, cmd: u32, len: usize) -> Vec<u8> {
    let mut buf = Vec::with_capacity(16 + len);
    buf.extend_from_slice(&PREFIX_55AA);
    buf.extend_from_slice(&seq.to_be_bytes());
    buf.extend_from_slice(&cmd.to_be_bytes());
    buf.extend_from_slice(&(len as u32).to_be_bytes());
    buf
}

fn finish_55aa_crc(seq: u32, cmd: u32, payload: &[u8]) -> Vec<u8> {
    let mut buf = header_55aa(seq, cmd, payload.len() + 8);
    buf.extend_from_slice(payload);
    let crc = crc32(&buf);
    buf.extend_from_slice(&crc.to_be_bytes());
    buf.extend_from_slice(&SUFFIX_55AA);
    buf
}

/// Paquete 6699 crudo: el payload va tal cual (sin encabezado de versión).
pub fn encode_6699(key: &[u8], seq: u32, cmd: u32, payload: &[u8], iv: [u8; 12]) -> Vec<u8> {
    let mut header = [0u8; 18];
    header[..4].copy_from_slice(&PREFIX_6699);
    header[6..10].copy_from_slice(&seq.to_be_bytes());
    header[10..14].copy_from_slice(&cmd.to_be_bytes());
    header[14..18].copy_from_slice(&((payload.len() + 28) as u32).to_be_bytes());
    let (ct, tag) = gcm_encrypt(key, &iv, &header[4..], payload);
    let mut out = Vec::with_capacity(18 + 12 + ct.len() + 16 + 4);
    out.extend_from_slice(&header);
    out.extend_from_slice(&iv);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&tag);
    out.extend_from_slice(&SUFFIX_6699);
    out
}

/// Clave de sesión de 3.4/3.5: XOR de los dos nonces cifrado con la local key.
pub fn session_key(version: Version, local_key: &Key, local_nonce: &[u8; 16], remote_nonce: &[u8; 16]) -> Key {
    let mut x = [0u8; 16];
    for i in 0..16 {
        x[i] = local_nonce[i] ^ remote_nonce[i];
    }
    let out = match version {
        // GCM sin tag con el nonce local como IV: en la práctica, AES-CTR.
        Version::V35 => gcm_encrypt(local_key, &local_nonce[..12], &[], &x).0,
        _ => ecb_encrypt(local_key, &x),
    };
    let mut key = [0u8; 16];
    key.copy_from_slice(&out[..16]);
    key
}

// ---------------------------------------------------------------------------
// Descubrimiento UDP
// ---------------------------------------------------------------------------

/// md5("yGAdlopoPVldABfn"): la clave fija de los broadcasts.
pub fn udp_key() -> Key {
    md5(b"yGAdlopoPVldABfn")
}

/// Si el payload no empieza con `{` pero sí 4 bytes después, lo de adelante es un retcode.
fn strip_retcode(payload: &[u8]) -> &[u8] {
    if payload.len() > 4 && payload[0] != b'{' && payload[4] == b'{' { &payload[4..] } else { payload }
}

fn decode_broadcast_55aa(buf: &[u8], key: &Key) -> Option<Vec<u8>> {
    if buf.len() < 24 || buf[..4] != PREFIX_55AA {
        return None;
    }
    let len = u32_at(buf, 12) as usize;
    let end = (16 + len).saturating_sub(8).min(buf.len()).max(16);
    let payload = strip_retcode(&buf[16..end]);
    if payload.first() == Some(&b'{') {
        return Some(payload.to_vec());
    }
    // Cifrado, con o sin el código de retorno de 4 bytes adelante (los 3.3 lo mandan).
    ecb_decrypt(key, payload).and_then(pkcs7_unpad).or_else(|| {
        let rest = payload.get(4..).filter(|r| !r.is_empty() && r.len().is_multiple_of(16))?;
        ecb_decrypt(key, rest).and_then(pkcs7_unpad)
    })
}

fn decode_broadcast_6699(buf: &[u8], key: &Key) -> Option<Vec<u8>> {
    if buf.len() < 18 + 12 + 16 || buf[..4] != PREFIX_6699 {
        return None;
    }
    let len = u32_at(buf, 14) as usize;
    if len < 28 || 18 + len > buf.len() {
        return None;
    }
    let plain = gcm_decrypt(key, &buf[18..30], &buf[4..18], &buf[30..18 + len - 16], &buf[18 + len - 16..18 + len])?;
    let mut out = strip_retcode(&plain).to_vec();
    while out.last() == Some(&0) {
        out.pop();
    }
    Some(out)
}

/// Lee un anuncio UDP de un dispositivo (3.1 en claro, 3.3/3.4 en 55AA, 3.5 en 6699).
pub fn decode_broadcast(buf: &[u8]) -> Option<Map<String, Value>> {
    let key = udp_key();
    let text = if buf.first() == Some(&b'{') {
        buf.to_vec()
    } else {
        decode_broadcast_55aa(buf, &key).or_else(|| decode_broadcast_6699(buf, &key))?
    };
    match serde_json::from_slice(&text) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crc32_estandar() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn padding_pkcs7() {
        assert_eq!(pkcs7_pad(b"").len(), 16);
        assert_eq!(pkcs7_unpad(pkcs7_pad(b"hola")), Some(b"hola".to_vec()));
        assert_eq!(pkcs7_unpad(vec![1, 2, 3, 0]), None);
    }

    #[test]
    fn un_paquete_3_5_ida_y_vuelta() {
        let mut codec = Codec::new(Version::V35, *b"0123456789abcdef");
        codec.session_key = Some(*b"fedcba9876543210");
        let body = br#"{"dps":{"20":true}}"#;
        let mut stream = codec.encode_from_device(9, cmd::STATUS, body, random_iv());
        stream.extend(codec.encode_from_device(10, cmd::HEART_BEAT, b"", random_iv()));
        let a = codec.next_frame(&mut stream, true).unwrap().unwrap();
        assert_eq!((a.seq, a.cmd, a.retcode), (9, cmd::STATUS, Some(0)));
        assert_eq!(extract_dps(&a.json().unwrap()).unwrap()["20"], json!(true));
        let b = codec.next_frame(&mut stream, true).unwrap().unwrap();
        assert_eq!(b.cmd, cmd::HEART_BEAT);
        assert!(b.payload.is_empty());
        assert!(stream.is_empty());
    }

    #[test]
    fn espera_si_el_paquete_llega_partido_y_descarta_basura() {
        let codec = Codec::new(Version::V35, *b"0123456789abcdef");
        let packet = codec.encode_from_device(1, cmd::STATUS, br#"{"dps":{}}"#, random_iv());
        let mut stream = b"basura".to_vec();
        stream.extend_from_slice(&packet[..20]);
        assert_eq!(codec.next_frame(&mut stream, true), Ok(None));
        stream.extend_from_slice(&packet[20..]);
        assert!(codec.next_frame(&mut stream, true).unwrap().is_some());
    }

    #[test]
    fn una_key_equivocada_no_descifra() {
        let codec = Codec::new(Version::V35, *b"0123456789abcdef");
        let mut stream = codec.encode_from_device(1, cmd::STATUS, b"{}", random_iv());
        let otra = Codec::new(Version::V35, *b"0123456789abcdeX");
        assert_eq!(otra.next_frame(&mut stream, true), Err(FrameError::Crypto));
    }

    #[test]
    fn extrae_dps_de_los_dos_formatos() {
        assert_eq!(extract_dps(&json!({"dps": {"20": true}})).unwrap().len(), 1);
        assert_eq!(extract_dps(&json!({"protocol": 4, "data": {"dps": {"22": 10}}})).unwrap()["22"], json!(10));
        assert!(extract_dps(&json!({"dps": "x"})).is_none());
        assert!(extract_dps(&json!("json obj data unvalid")).is_none());
    }
}
