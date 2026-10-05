//! Descubrimiento LAN de dispositivos Tuya por UDP.
//!  - 6666: v3.1, JSON plano
//!  - 6667: v3.3/3.4, formato 55AA, AES-128-ECB con la UDP key
//!  - 7000: v3.5, formato 6699, AES-128-GCM con la UDP key (AAD = header)
//!
//! Los v3.5 responden cuando alguien manda un broadcast "from app" a 7000.

use super::protocol::{cmd, decode_broadcast, encode_6699, random_iv, udp_key};
use crate::js;
use indexmap::IndexMap;
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

const PORTS: [u16; 3] = [6666, 6667, 7000];
const POKE_EVERY: Duration = Duration::from_secs(6);
/// Si un foco no se anunció en tanto tiempo, estuvo apagado: cuando vuelve cuenta como novedad.
const REAPPEAR_AFTER_MS: f64 = 45_000.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    pub ip: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub last_seen: f64,
}

type OnSeen = dyn Fn(Found, bool) + Send + Sync;
type OnLog = dyn Fn(String) + Send + Sync;

pub struct Discovery {
    found: Mutex<IndexMap<String, Found>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    on_seen: Box<OnSeen>,
    on_log: Box<OnLog>,
}

/// IPs IPv4 de la máquina (sin loopback) con su dirección de broadcast.
pub fn local_broadcasts() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => {
                let (ip, mask) = (u32::from(v4.ip), u32::from(v4.netmask));
                Some((v4.ip, Ipv4Addr::from((ip & mask) | !mask)))
            }
            _ => None,
        })
        .collect()
}

/// Un socket UDP compartible: si otro proceso (p. ej. `luces scan`) escucha el mismo puerto,
/// los dos reciben los broadcasts.
fn shared_udp_socket(port: u16) -> std::io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    #[cfg(unix)]
    sock.set_reuse_port(true)?;
    sock.bind(&SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).into())?;
    sock.set_nonblocking(true)?;
    UdpSocket::from_std(sock.into())
}

impl Discovery {
    /// `on_seen(found, novedad)` se llama con cada anuncio; `novedad` es si el foco es nuevo,
    /// cambió de IP o reapareció después de un rato sin anunciarse.
    pub fn new(on_seen: impl Fn(Found, bool) + Send + Sync + 'static, on_log: impl Fn(String) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            found: Mutex::new(IndexMap::new()),
            tasks: Mutex::new(Vec::new()),
            on_seen: Box::new(on_seen),
            on_log: Box::new(on_log),
        })
    }

    pub fn start(self: &Arc<Self>) {
        let mut tasks = self.tasks.lock().unwrap();
        for port in PORTS {
            match shared_udp_socket(port) {
                Ok(sock) => {
                    let me = self.clone();
                    tasks.push(tokio::spawn(async move { me.listen(sock, port).await }));
                }
                Err(e) => (self.on_log)(format!("udp {port}: {e}")),
            }
        }
        tasks.push(tokio::spawn(async {
            let mut every = tokio::time::interval(POKE_EVERY);
            loop {
                every.tick().await;
                poke().await;
            }
        }));
    }

    pub fn stop(&self) {
        for task in self.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }

    pub fn found(&self) -> Vec<Found> {
        self.found.lock().unwrap().values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<Found> {
        self.found.lock().unwrap().get(id).cloned()
    }

    async fn listen(&self, sock: UdpSocket, port: u16) {
        let mut buf = vec![0u8; 65_536];
        loop {
            match sock.recv_from(&mut buf).await {
                Ok((n, from)) => self.handle(&buf[..n], from.ip().to_string()),
                Err(e) => {
                    (self.on_log)(format!("udp {port}: {e}"));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    pub fn handle(&self, msg: &[u8], from: String) {
        let Some(data) = decode_broadcast(msg) else { return };
        let Some(gw_id) = data.get("gwId").filter(|v| js::truthy(v)) else { return };
        let text = |k: &str| js::nullish(data.get(k)).map(js::string);
        let entry = Found {
            id: js::string(gw_id),
            ip: text("ip").unwrap_or(from),
            version: text("version").unwrap_or_else(|| "3.1".into()),
            product_key: data.get("productKey").filter(|v| js::truthy(v)).map(js::string),
            uuid: data.get("uuid").filter(|v| js::truthy(v)).map(js::string),
            last_seen: js::now_ms(),
        };
        let announce = {
            let mut found = self.found.lock().unwrap();
            let prev = found.insert(entry.id.clone(), entry.clone());
            match prev {
                None => true,
                Some(prev) => prev.ip != entry.ip || entry.last_seen - prev.last_seen > REAPPEAR_AFTER_MS,
            }
        };
        (self.on_seen)(entry, announce);
    }
}

/// Manda el broadcast "from app" por cada interfaz: los 3.5 contestan al toque.
async fn poke() {
    for (address, broadcast) in local_broadcasts() {
        let payload = js::stringify(&serde_json::json!({ "from": "app", "ip": address.to_string() }));
        let packet = encode_6699(&udp_key(), 0, cmd::REQ_DEVINFO, payload.as_bytes(), random_iv());
        if let Ok(sock) = UdpSocket::bind(SocketAddrV4::new(address, 0)).await
            && sock.set_broadcast(true).is_ok()
        {
            let _ = sock.send_to(&packet, SocketAddrV4::new(broadcast, 7000)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn avisa_la_primera_vez_y_cuando_cambia_la_ip() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let d = Discovery::new(
            move |_, novedad| {
                if novedad {
                    c.fetch_add(1, Ordering::SeqCst);
                }
            },
            |_| {},
        );
        let anuncio = |ip: &str| serde_json::json!({ "gwId": "abc", "ip": ip, "version": "3.5", "productKey": "pk" }).to_string();
        d.handle(anuncio("192.168.1.9").as_bytes(), "192.168.1.9".into());
        d.handle(anuncio("192.168.1.9").as_bytes(), "192.168.1.9".into());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        d.handle(anuncio("192.168.1.10").as_bytes(), "192.168.1.10".into());
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let f = d.get("abc").unwrap();
        assert_eq!((f.ip.as_str(), f.version.as_str(), f.product_key.as_deref()), ("192.168.1.10", "3.5", Some("pk")));
        assert!(!js::stringify(&f).contains("uuid"));
    }

    #[test]
    fn avisa_de_nuevo_si_reaparece_despues_de_un_rato() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let d = Discovery::new(
            move |_, novedad| {
                if novedad {
                    c.fetch_add(1, Ordering::SeqCst);
                }
            },
            |_| {},
        );
        let msg = br#"{"gwId":"abc","ip":"192.168.1.9"}"#;
        d.handle(msg, "192.168.1.9".into());
        d.found.lock().unwrap().get_mut("abc").unwrap().last_seen -= REAPPEAR_AFTER_MS + 1.0;
        d.handle(msg, "192.168.1.9".into());
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ignora_lo_que_no_es_un_anuncio() {
        let d = Discovery::new(|_, _| panic!("no debería avisar"), |_| {});
        d.handle(b"hola", "1.2.3.4".into());
        d.handle(br#"{"ip":"1.2.3.4"}"#, "1.2.3.4".into());
        assert!(d.found().is_empty());
    }
}
