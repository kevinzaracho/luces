//! Conexión TCP con un foco (puerto 6668): handshake, heartbeat y comandos.
//!
//! Reemplaza a `tuyapi`. Una `Session` es una conexión ya negociada; `run` la atiende hasta
//! que se corta: lee lo que manda el foco, le escribe lo que piden por el canal de comandos
//! y manda un heartbeat cada 10 s (si no contesta, la da por muerta).

use super::protocol::{Codec, Frame, FrameError, Key, Version, cmd, extract_dps, hmac_sha256, random_iv, session_key};
use crate::js;
use serde_json::{Map, Value, json};
use std::fmt;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, interval_at, sleep_until, timeout};

pub const PORT: u16 = 6668;
const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const PING_PERIOD: Duration = Duration::from_secs(10);
/// Sin noticias del foco tanto tiempo después de un ping, la conexión está muerta.
const PONG_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct DeviceOptions {
    pub id: String,
    pub key: String,
    pub ip: String,
    pub version: String,
    pub port: u16,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Unsupported(String),
    BadKeyFormat,
    ConnectTimeout,
    /// El foco cortó la conexión durante el handshake: es lo que hace con una key equivocada.
    ClosedDuringHandshake,
    /// El foco firmó el handshake con otra key.
    HandshakeMismatch,
    /// No se pudo descifrar lo que mandó el foco.
    Undecryptable,
    Closed,
    HeartbeatTimeout,
    WriteTimeout,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Unsupported(v) => write!(f, "protocolo {v} no soportado (sólo 3.1, 3.3, 3.4 y 3.5)"),
            Self::BadKeyFormat => write!(f, "la local key tiene que tener 16 caracteres"),
            Self::ConnectTimeout => write!(f, "connection timed out"),
            Self::ClosedDuringHandshake => write!(f, "la lámpara cortó el handshake (¿local key incorrecta?)"),
            Self::HandshakeMismatch => write!(f, "el handshake no coincide (¿local key incorrecta?)"),
            Self::Undecryptable => write!(f, "no se pudo descifrar la respuesta (¿local key incorrecta?)"),
            Self::Closed => write!(f, "la lámpara cerró la conexión"),
            Self::HeartbeatTimeout => write!(f, "no responde al heartbeat"),
            Self::WriteTimeout => write!(f, "timeout escribiendo al socket"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Lo que se le puede pedir a una sesión abierta.
#[derive(Debug)]
pub enum Command {
    /// DPs a escribir (dpId → valor). No espera respuesta: el estado nuevo llega por STATUS.
    Set(Map<String, Value>),
    /// Pide todos los DPs; avisa cuando llega la respuesta.
    Query(oneshot::Sender<()>),
    /// Avisa cuando todo lo encolado antes ya salió por el socket.
    Flush(oneshot::Sender<()>),
}

/// Lo que la sesión reporta mientras está abierta.
#[derive(Debug)]
pub enum Event {
    Dps(Map<String, Value>),
    /// Un paquete que no se pudo leer (no corta la conexión).
    Error(String),
}

pub struct Session {
    rd: OwnedReadHalf,
    writer: Writer,
    buf: Vec<u8>,
}

struct Writer {
    wr: OwnedWriteHalf,
    codec: Codec,
    seq: u32,
    id: String,
}

impl Writer {
    async fn send(&mut self, cmd: u32, payload: &[u8]) -> Result<(), Error> {
        self.seq = self.seq.wrapping_add(1);
        let packet = self.codec.encode(self.seq, cmd, payload, random_iv());
        timeout(WRITE_TIMEOUT, self.wr.write_all(&packet)).await.map_err(|_| Error::WriteTimeout)??;
        Ok(())
    }

    async fn query(&mut self) -> Result<(), Error> {
        // Igual que tuyapi: `t` como texto y redondeado.
        let t = js::num_string(js::round(js::now_ms() / 1000.0));
        let payload = json!({ "gwId": self.id, "devId": self.id, "t": t, "dps": {}, "uid": self.id });
        let cmd = if self.codec.version.negotiates() { cmd::DP_QUERY_NEW } else { cmd::DP_QUERY };
        self.send(cmd, payload.to_string().as_bytes()).await
    }

    async fn set(&mut self, dps: Map<String, Value>) -> Result<(), Error> {
        let t = (js::now_ms() / 1000.0).floor() as i64;
        let (cmd, payload) = if self.codec.version.negotiates() {
            let data = json!({ "ctype": 0, "devId": self.id, "gwId": self.id, "uid": "", "dps": dps });
            (cmd::CONTROL_NEW, json!({ "data": data, "protocol": 5, "t": t }))
        } else {
            (cmd::CONTROL, json!({ "devId": self.id, "gwId": self.id, "uid": "", "t": t, "dps": dps }))
        };
        self.send(cmd, payload.to_string().as_bytes()).await?;
        if self.codec.version == Version::V35 {
            self.seq = self.seq.wrapping_add(1); // tuyapi saltea uno en 3.5
        }
        Ok(())
    }
}

impl Session {
    /// Conecta y, en 3.4/3.5, negocia la clave de sesión. El que llama pone el timeout total.
    pub async fn connect(opts: &DeviceOptions) -> Result<Session, Error> {
        let version = Version::parse(&opts.version).ok_or_else(|| Error::Unsupported(opts.version.clone()))?;
        let key: Key = opts.key.as_bytes().try_into().map_err(|_| Error::BadKeyFormat)?;
        let stream =
            timeout(TCP_CONNECT_TIMEOUT, TcpStream::connect((opts.ip.as_str(), opts.port))).await.map_err(|_| Error::ConnectTimeout)??;
        let _ = stream.set_nodelay(true);
        let (rd, wr) = stream.into_split();
        let mut session = Session {
            rd,
            writer: Writer { wr, codec: Codec::new(version, key), seq: 0, id: opts.id.clone() },
            buf: Vec::with_capacity(1024),
        };
        if version.negotiates() {
            session.negotiate().await?;
        }
        Ok(session)
    }

    /// Lee hasta tener un paquete completo.
    async fn read_frame(&mut self) -> Result<Frame, Error> {
        let mut chunk = [0u8; 2048];
        loop {
            match self.writer.codec.next_frame(&mut self.buf, true) {
                Ok(Some(frame)) => return Ok(frame),
                Ok(None) | Err(FrameError::Malformed) => {}
                Err(FrameError::Crypto) => return Err(Error::Undecryptable),
            }
            let n = self.rd.read(&mut chunk).await?;
            if n == 0 {
                return Err(Error::ClosedDuringHandshake);
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// 0x03 (nonce local) → 0x04 (nonce remoto + HMAC del local) → 0x05 (HMAC del remoto).
    async fn negotiate(&mut self) -> Result<(), Error> {
        let local_key = self.writer.codec.local_key;
        let mut local_nonce = [0u8; 16];
        rand::fill(&mut local_nonce);
        self.writer.send(cmd::SESS_KEY_NEG_START, &local_nonce).await?;
        loop {
            let frame = self.read_frame().await?;
            if frame.cmd != cmd::SESS_KEY_NEG_RES {
                continue;
            }
            if frame.payload.len() < 48 {
                return Err(Error::HandshakeMismatch);
            }
            let mut remote_nonce = [0u8; 16];
            remote_nonce.copy_from_slice(&frame.payload[..16]);
            if frame.payload[16..48] != hmac_sha256(&local_key, &local_nonce) {
                return Err(Error::HandshakeMismatch);
            }
            self.writer.seq = frame.seq.wrapping_sub(1);
            self.writer.send(cmd::SESS_KEY_NEG_FINISH, &hmac_sha256(&local_key, &remote_nonce)).await?;
            self.writer.codec.session_key = Some(session_key(self.writer.codec.version, &local_key, &local_nonce, &remote_nonce));
            return Ok(());
        }
    }

    /// Atiende la conexión hasta que se corta. Devuelve `Ok` sólo si se cerró el canal de
    /// comandos (o sea, la soltamos nosotros).
    pub async fn run(self, mut commands: mpsc::UnboundedReceiver<Command>, mut on_event: impl FnMut(Event)) -> Result<(), Error> {
        let Session { mut rd, mut writer, mut buf } = self;
        // Igual que `issueGetOnConnect` de tuyapi: el estado completo apenas conecta.
        writer.query().await?;
        let mut pending: Vec<oneshot::Sender<()>> = Vec::new();
        let mut ping = interval_at(Instant::now() + PING_PERIOD, PING_PERIOD);
        let mut pong_deadline: Option<Instant> = None;
        let mut chunk = [0u8; 4096];
        let mut reported_garbage = false;
        loop {
            let deadline = pong_deadline.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
            tokio::select! {
                n = rd.read(&mut chunk) => {
                    let n = n?;
                    if n == 0 {
                        return Err(Error::Closed);
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    loop {
                        let frame = match writer.codec.next_frame(&mut buf, true) {
                            Ok(Some(frame)) => frame,
                            Ok(None) => break,
                            Err(e) => {
                                if !reported_garbage {
                                    reported_garbage = true;
                                    on_event(Event::Error(match e {
                                        FrameError::Crypto => "paquete que no se pudo descifrar".into(),
                                        FrameError::Malformed => "paquete mal formado".into(),
                                    }));
                                }
                                continue;
                            }
                        };
                        // Cualquier paquete prueba que la conexión sigue viva.
                        pong_deadline = None;
                        if let Some(dps) = frame.json().as_ref().and_then(extract_dps) {
                            on_event(Event::Dps(dps));
                        }
                        if frame.cmd == cmd::DP_QUERY_NEW || frame.cmd == cmd::DP_QUERY {
                            for done in pending.drain(..) {
                                let _ = done.send(());
                            }
                        }
                    }
                }
                command = commands.recv() => match command {
                    None => return Ok(()),
                    Some(Command::Set(dps)) => writer.set(dps).await?,
                    Some(Command::Query(done)) => {
                        writer.query().await?;
                        pending.push(done);
                    }
                    Some(Command::Flush(done)) => {
                        let _ = done.send(());
                    }
                },
                _ = ping.tick() => {
                    writer.send(cmd::HEART_BEAT, b"").await?;
                    if pong_deadline.is_none() {
                        pong_deadline = Some(Instant::now() + PONG_TIMEOUT);
                    }
                }
                _ = sleep_until(deadline), if pong_deadline.is_some() => return Err(Error::HeartbeatTimeout),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuya::fake::{FakeBulb, INITIAL_STATE, KEY};

    fn options(port: u16) -> DeviceOptions {
        DeviceOptions {
            id: "devid123".into(),
            key: String::from_utf8(KEY.to_vec()).unwrap(),
            ip: "127.0.0.1".into(),
            version: "3.5".into(),
            port,
        }
    }

    #[tokio::test]
    async fn negocia_lee_el_estado_y_escribe_dps() {
        let FakeBulb { port, sets: mut received, push } = FakeBulb::start().await;

        let session = Session::connect(&options(port)).await.expect("handshake");
        let (tx, rx) = mpsc::unbounded_channel();
        let (events_tx, mut events) = mpsc::unbounded_channel();
        let run = tokio::spawn(session.run(rx, move |e| {
            let _ = events_tx.send(e);
        }));

        // El estado inicial llega solo, sin pedirlo.
        let Some(Event::Dps(dps)) = events.recv().await else { panic!("sin estado inicial") };
        assert_eq!(dps["22"], json!(500));

        // Un set vuelve como STATUS con los valores nuevos.
        let mut set = Map::new();
        set.insert("20".into(), json!(true));
        set.insert("22".into(), json!(800));
        tx.send(Command::Set(set)).unwrap();
        let Some(Event::Dps(dps)) = events.recv().await else { panic!("sin STATUS") };
        assert_eq!(dps["22"], json!(800));

        // Un query avisa cuando llega la respuesta.
        let (done_tx, done_rx) = oneshot::channel();
        tx.send(Command::Query(done_tx)).unwrap();
        timeout(Duration::from_secs(2), done_rx).await.expect("query sin respuesta").unwrap();
        let Some(Event::Dps(_)) = events.recv().await else { panic!("la respuesta del query no trajo DPs") };

        // Lo que el foco reporta por su cuenta (la tecla, la app) también llega.
        let mut pushed = Map::new();
        pushed.insert("20".into(), json!(false));
        push.send(pushed).unwrap();
        let Some(Event::Dps(dps)) = events.recv().await else { panic!("sin el cambio externo") };
        assert_eq!(dps["20"], json!(false));

        // Flush contesta cuando lo anterior ya salió.
        let (done_tx, done_rx) = oneshot::channel();
        tx.send(Command::Flush(done_tx)).unwrap();
        timeout(Duration::from_secs(2), done_rx).await.expect("flush sin respuesta").unwrap();

        // Soltar el canal cierra la sesión limpia.
        drop(tx);
        assert!(run.await.unwrap().is_ok());
        let set = received.recv().await.unwrap();
        assert_eq!(set["protocol"], json!(5));
        assert_eq!(set["data"]["dps"], json!({"20": true, "22": 800}));
        assert_eq!(set["data"]["devId"], json!("devid123"));
        assert!(received.recv().await.is_none());
    }

    #[tokio::test]
    async fn con_otra_key_el_handshake_falla_en_vez_de_colgarse() {
        let FakeBulb { port, .. } = FakeBulb::with(*b"otra-key-1234567", INITIAL_STATE).await;
        let err = timeout(Duration::from_secs(3), Session::connect(&options(port))).await.expect("no debería colgarse");
        assert!(matches!(err, Err(Error::ClosedDuringHandshake)), "{:?}", err.err());
    }

    #[tokio::test]
    async fn rechaza_versiones_y_keys_invalidas_sin_conectar() {
        let mut opts = options(1);
        opts.version = "4.0".into();
        assert!(matches!(Session::connect(&opts).await, Err(Error::Unsupported(_))));
        let mut opts = options(1);
        opts.key = "corta".into();
        assert!(matches!(Session::connect(&opts).await, Err(Error::BadKeyFormat)));
    }
}
