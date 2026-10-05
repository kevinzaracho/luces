//! Avisos al front (SSE) y log a la terminal.

use serde::Serialize;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Un evento SSE ya serializado.
#[derive(Clone, Debug)]
pub struct SseEvent {
    pub event: &'static str,
    pub data: Arc<str>,
}

#[derive(Clone)]
pub struct Hub {
    tx: broadcast::Sender<SseEvent>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        Self { tx: broadcast::channel(512).0 }
    }

    /// Manda un evento a todos los clientes conectados (si no hay ninguno, ni lo serializa).
    pub fn emit<T: Serialize + ?Sized>(&self, event: &'static str, data: &T) {
        if self.tx.receiver_count() > 0 {
            let _ = self.tx.send(SseEvent { event, data: crate::js::stringify(data).into() });
        }
    }

    /// Igual que `emit`, pero arma el dato sólo si alguien lo va a recibir.
    pub fn emit_with<T: Serialize>(&self, event: &'static str, data: impl FnOnce() -> T) {
        if self.tx.receiver_count() > 0 {
            self.emit(event, &data());
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SseEvent> {
        self.tx.subscribe()
    }
}

/// `[luces 14:35:02] …`, con una línea con la fecha al arrancar y cada vez que cambia el día
/// (el log del LaunchAgent junta varios días).
pub fn log(msg: impl std::fmt::Display) {
    static LAST_DAY: Mutex<String> = Mutex::new(String::new());
    let (day, time) = local_now();
    let mut last = LAST_DAY.lock().unwrap_or_else(|e| e.into_inner());
    if *last != day {
        println!("[luces] ── {day} ──");
        *last = day;
    }
    println!("[luces {time}] {msg}");
}

/// Fecha (d/m/aaaa) y hora (hh:mm:ss) locales.
fn local_now() -> (String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    #[cfg(unix)]
    {
        let t = secs as libc::time_t;
        // SAFETY: localtime_r es reentrante y sólo escribe en `tm`, que es nuestro.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return (
                format!("{}/{}/{}", tm.tm_mday, tm.tm_mon + 1, tm.tm_year + 1900),
                format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec),
            );
        }
    }
    utc(secs)
}

/// Respaldo en UTC (días → fecha civil, algoritmo de Howard Hinnant).
fn utc(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let s = secs % 86_400;
    (format!("{d}/{m}/{y}"), format!("{:02}:{:02}:{:02} UTC", s / 3600, s % 3600 / 60, s % 60))
}

#[cfg(test)]
mod tests {
    #[test]
    fn fecha_utc_de_respaldo() {
        assert_eq!(super::utc(0), ("1/1/1970".into(), "00:00:00 UTC".into()));
        assert_eq!(super::utc(1_791_225_302), ("5/10/2026".into(), "18:35:02 UTC".into()));
    }
}
