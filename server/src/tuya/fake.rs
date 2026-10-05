//! Un foco 3.5 de mentira para los tests: hace su lado del handshake, contesta queries y
//! heartbeats, y a cada set le responde con el ack y un STATUS con los DPs nuevos. También
//! puede reportar cambios por su cuenta, como cuando alguien lo prende con la tecla o la app.

use super::protocol::{Codec, Version, cmd, hmac_sha256, random_iv, session_key};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

pub const KEY: &[u8; 16] = b"0123456789abcdef";

/// Estado que reporta el foco cuando le piden los DPs.
pub const INITIAL_STATE: &str = r#"{"20":true,"21":"white","22":500,"23":0,"24":"000003e803e8"}"#;

pub struct FakeBulb {
    pub port: u16,
    /// Cada set recibido (el JSON completo).
    pub sets: mpsc::UnboundedReceiver<Value>,
    /// DPs que el foco reporta por su cuenta (STATUS sin que nadie pregunte).
    pub push: mpsc::UnboundedSender<Map<String, Value>>,
}

impl FakeBulb {
    /// Un foco con `KEY` y el estado inicial de siempre.
    pub async fn start() -> Self {
        Self::with(*KEY, INITIAL_STATE).await
    }

    pub async fn with(key: [u8; 16], initial: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sets_tx, sets) = mpsc::unbounded_channel();
        let (push, push_rx) = mpsc::unbounded_channel();
        let state: Map<String, Value> = serde_json::from_str(initial).unwrap();
        tokio::spawn(async move { serve(&listener, key, state, sets_tx, push_rx).await });
        Self { port, sets, push }
    }
}

async fn serve(
    listener: &TcpListener,
    key: [u8; 16],
    mut state: Map<String, Value>,
    sets: mpsc::UnboundedSender<Value>,
    mut push: mpsc::UnboundedReceiver<Map<String, Value>>,
) {
    let Ok((mut sock, _)) = listener.accept().await else { return };
    let mut codec = Codec::new(Version::V35, key);
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut seq = 100;
    let mut remote_nonce = [0u8; 16];
    rand::fill(&mut remote_nonce);
    let mut local_nonce = [0u8; 16];
    let status = |dps: &Map<String, Value>| {
        let mut payload = b"3.5\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        payload.extend_from_slice(json!({ "protocol": 4, "t": 1, "data": { "dps": dps } }).to_string().as_bytes());
        payload
    };
    loop {
        let frame = loop {
            match codec.next_frame(&mut buf, false) {
                Ok(Some(f)) => break f,
                Ok(None) => {}
                Err(_) => return, // con otra key no se entiende nada: corta, como el foco real
            }
            tokio::select! {
                n = sock.read(&mut chunk) => match n {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                },
                Some(dps) = push.recv(), if codec.session_key.is_some() => {
                    state.extend(dps.clone());
                    seq += 1;
                    if sock.write_all(&codec.encode_from_device(seq, cmd::STATUS, &status(&dps), random_iv())).await.is_err() {
                        return;
                    }
                }
            }
        };
        seq += 1;
        let reply = |codec: &Codec, cmd: u32, payload: &[u8]| codec.encode_from_device(seq, cmd, payload, random_iv());
        let out = match frame.cmd {
            cmd::SESS_KEY_NEG_START => {
                local_nonce.copy_from_slice(&frame.payload);
                let mut p = remote_nonce.to_vec();
                p.extend_from_slice(&hmac_sha256(&key, &local_nonce));
                reply(&codec, cmd::SESS_KEY_NEG_RES, &p)
            }
            cmd::SESS_KEY_NEG_FINISH => {
                assert_eq!(frame.payload, hmac_sha256(&key, &remote_nonce));
                codec.session_key = Some(session_key(Version::V35, &key, &local_nonce, &remote_nonce));
                continue;
            }
            cmd::DP_QUERY_NEW => reply(&codec, cmd::DP_QUERY_NEW, json!({ "dps": state }).to_string().as_bytes()),
            cmd::CONTROL_NEW => {
                let msg: Value = serde_json::from_slice(&frame.payload).expect("set en JSON");
                let dps = msg["data"]["dps"].as_object().cloned().unwrap_or_default();
                state.extend(dps.clone());
                let _ = sets.send(msg);
                let mut out = reply(&codec, cmd::CONTROL_NEW, b"");
                out.extend(reply(&codec, cmd::STATUS, &status(&dps)));
                out
            }
            cmd::HEART_BEAT => reply(&codec, cmd::HEART_BEAT, b""),
            other => panic!("comando inesperado {other}"),
        };
        if sock.write_all(&out).await.is_err() {
            return;
        }
    }
}
