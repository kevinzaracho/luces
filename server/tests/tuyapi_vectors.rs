//! El protocolo contra la implementación de referencia: `tests/fixtures/tuyapi-vectors.json`
//! se generó con tuyapi 7.7.1 (lo que usaba el server en Node) y fija byte a byte cómo se
//! arman y se leen los paquetes, la clave de sesión, los anuncios UDP y la firma de la API cloud.

use luces::js;
use luces::tuya::cloud::{gcm_encrypt_b64, request_keys, sign_string};
use luces::tuya::protocol::{Codec, Key, Version, crc32, decode_broadcast, extract_dps, hex, hmac_sha256, session_key, udp_key};
use serde_json::Value;

fn vectors() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tuyapi-vectors.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("JSON")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn key16(bytes: &[u8]) -> Key {
    bytes.try_into().expect("16 bytes")
}

fn codec(v: &Value, entry: &Value) -> Codec {
    let version = Version::parse(entry["version"].as_str().unwrap()).unwrap();
    let mut codec = Codec::new(version, key16(v["key"].as_str().unwrap().as_bytes()));
    if let Some(session) = entry["session"].as_str() {
        codec.session_key = Some(key16(&unhex(session)));
    }
    codec
}

#[test]
fn arma_los_paquetes_igual_que_tuyapi() {
    let v = vectors();
    let cases = v["encode"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let codec = codec(&v, case);
        let iv: [u8; 12] = case["ivAscii"].as_str().unwrap().as_bytes().try_into().unwrap();
        let packet = codec.encode(
            case["seq"].as_u64().unwrap() as u32,
            case["cmd"].as_u64().unwrap() as u32,
            &unhex(case["payloadHex"].as_str().unwrap()),
            iv,
        );
        assert_eq!(
            hex(&packet),
            case["packetHex"].as_str().unwrap(),
            "v{} cmd {} sesión {}",
            case["version"],
            case["cmd"],
            case["session"]
        );
    }
}

#[test]
fn lee_los_paquetes_del_foco_igual_que_tuyapi() {
    let v = vectors();
    for case in v["decode"].as_array().unwrap() {
        let codec = codec(&v, case);
        let mut stream = unhex(case["packetHex"].as_str().unwrap());
        let frame = codec.next_frame(&mut stream, true).unwrap().expect("paquete completo");
        assert!(stream.is_empty());
        let what = format!("v{} cmd {}", case["version"], case["cmd"]);
        assert_eq!(u64::from(frame.cmd), case["cmd"].as_u64().unwrap(), "{what}");
        assert_eq!(u64::from(frame.seq), case["seq"].as_u64().unwrap(), "{what}");
        match &case["payload"] {
            Value::Bool(false) => assert!(frame.payload.is_empty(), "{what}"),
            Value::Object(p) if p.contains_key("hex") => assert_eq!(hex(&frame.payload), p["hex"].as_str().unwrap(), "{what}"),
            expected => assert_eq!(extract_dps(&frame.json().expect("JSON")), extract_dps(expected), "{what}"),
        }
    }
}

#[test]
fn deriva_la_clave_de_sesion_igual_que_tuyapi() {
    let v = vectors();
    let local_key = key16(v["key"].as_str().unwrap().as_bytes());
    for case in v["sessionKey"].as_array().unwrap() {
        let version = Version::parse(case["version"].as_str().unwrap()).unwrap();
        let local: [u8; 16] = unhex(case["localHex"].as_str().unwrap()).try_into().unwrap();
        let remote: [u8; 16] = unhex(case["remoteHex"].as_str().unwrap()).try_into().unwrap();
        assert_eq!(hex(&session_key(version, &local_key, &local, &remote)), case["sessionKeyHex"].as_str().unwrap());
        assert_eq!(hex(&hmac_sha256(&local_key, &local)), case["hmacLocalHex"].as_str().unwrap());
    }
}

#[test]
fn lee_los_anuncios_udp_de_las_tres_versiones() {
    let v = vectors();
    assert_eq!(hex(&udp_key()), v["udpKeyHex"].as_str().unwrap());
    for case in v["discovery"].as_array().unwrap() {
        let decoded = decode_broadcast(&unhex(case["packetHex"].as_str().unwrap())).expect("anuncio legible");
        assert_eq!(Value::Object(decoded), case["decoded"]);
    }
}

#[test]
fn crc_igual_que_tuyapi() {
    for case in vectors()["crc"].as_array().unwrap() {
        assert_eq!(u64::from(crc32(&unhex(case["hex"].as_str().unwrap()))), case["crc"].as_u64().unwrap());
    }
}

#[test]
fn firma_y_cifra_las_requests_de_la_api_cloud_igual_que_el_server_node() {
    let c = &vectors()["cloud"];
    let s = |k: &str| c[k].as_str().unwrap().to_string();
    let (hash_key, secret) = request_keys(&s("rid"), &s("refresh"));
    assert_eq!(hash_key, s("hashKey"));
    assert_eq!(secret, s("secret"));
    let nonce: [u8; 12] = s("nonce").as_bytes().try_into().unwrap();
    let query_enc = gcm_encrypt_b64(&s("paramsJson"), &secret, nonce);
    assert_eq!(query_enc, s("queryEnc"));
    let headers = [
        ("X-appKey", "HA_3y9q4ak7g4ephrvke".to_string()),
        ("X-requestId", s("rid")),
        ("X-sid", String::new()),
        ("X-time", s("xtime")),
        ("X-token", s("access")),
    ];
    let sign_str = sign_string(&headers, &query_enc, "");
    assert_eq!(sign_str, s("signStr"));
    assert_eq!(hex(&hmac_sha256(hash_key.as_bytes(), sign_str.as_bytes())), s("sign"));
    assert!(s("url").ends_with(&format!("?encdata={}", js::form_urlencode(&query_enc))));
}
