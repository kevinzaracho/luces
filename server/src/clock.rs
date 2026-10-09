//! Hora local de la Mac: pasar de milisegundos a fecha y hora de pared y al revés.
//!
//! Los horarios se piensan en hora local ("a las 7:30 de lunes a viernes"). La zona la pone el
//! sistema (`localtime_r`/`mktime`); los tests usan una zona fija para no depender de la Mac.

/// Una fecha y hora de pared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// 1-12
    pub month: u32,
    pub day: u32,
    /// 0 = domingo … 6 = sábado (como `Date.getDay()`).
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

pub trait Zone: Send + Sync {
    fn parts(&self, ms: f64) -> LocalTime;
    /// Milisegundos de una fecha y hora locales. Días fuera de rango se normalizan
    /// (el 32 de octubre es el 1 de noviembre; el día 0, el último del mes anterior).
    fn at(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> f64;
}

/// La zona horaria de la Mac.
pub struct SystemZone;

#[cfg(unix)]
impl Zone for SystemZone {
    fn parts(&self, ms: f64) -> LocalTime {
        let t = (ms / 1000.0).floor() as libc::time_t;
        // SAFETY: localtime_r es reentrante y sólo escribe en `tm`, que es nuestro.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return FixedZone(0).parts(ms);
        }
        LocalTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            weekday: tm.tm_wday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }

    fn at(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> f64 {
        // SAFETY: mktime sólo lee y normaliza `tm`, que es nuestro.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        tm.tm_year = year - 1900;
        tm.tm_mon = month as i32 - 1;
        tm.tm_mday = day;
        tm.tm_hour = hour as i32;
        tm.tm_min = minute as i32;
        tm.tm_isdst = -1; // que decida el sistema si hay horario de verano
        let t = unsafe { libc::mktime(&mut tm) };
        if t == -1 {
            return FixedZone(0).at(year, month, day, hour, minute);
        }
        t as f64 * 1000.0
    }
}

#[cfg(not(unix))]
impl Zone for SystemZone {
    fn parts(&self, ms: f64) -> LocalTime {
        FixedZone(0).parts(ms)
    }
    fn at(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> f64 {
        FixedZone(0).at(year, month, day, hour, minute)
    }
}

/// Una zona con desfasaje fijo respecto de UTC, en minutos (Buenos Aires: -180).
pub struct FixedZone(pub i32);

/// Días desde 1970-01-01 de una fecha civil (algoritmo de Howard Hinnant). Acepta días fuera
/// de rango: se suman tal cual.
fn days_from_civil(year: i32, month: u32, day: i32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468 + i64::from(day) - 1
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + i64::from(m <= 2)) as i32, m as u32, d as u32)
}

impl Zone for FixedZone {
    fn parts(&self, ms: f64) -> LocalTime {
        let local = (ms / 60_000.0).floor() as i64 + i64::from(self.0);
        let days = local.div_euclid(1440);
        let mins = local.rem_euclid(1440);
        let (year, month, day) = civil_from_days(days);
        LocalTime {
            year,
            month,
            day,
            weekday: (days + 4).rem_euclid(7) as u32, // el 1/1/1970 fue jueves
            hour: (mins / 60) as u32,
            minute: (mins % 60) as u32,
        }
    }

    fn at(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> f64 {
        let mins = days_from_civil(year, month, day) * 1440 + i64::from(hour) * 60 + i64::from(minute) - i64::from(self.0);
        mins as f64 * 60_000.0
    }
}

/// Nombre IANA de la zona de la Mac (para que la web muestre las horas como las ve el server).
pub fn system_timezone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ")
        && !tz.is_empty()
        && !tz.starts_with(':')
    {
        return Some(tz);
    }
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let link = link.to_string_lossy();
    link.split_once("zoneinfo/").map(|(_, name)| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zona_fija_ida_y_vuelta() {
        let ba = FixedZone(-180);
        // 9/10/2026 14:48 en Buenos Aires = 17:48 UTC, un viernes
        let ms = ba.at(2026, 10, 9, 14, 48);
        assert_eq!(ms, 1_791_568_080_000.0);
        assert_eq!(ba.parts(ms), LocalTime { year: 2026, month: 10, day: 9, weekday: 5, hour: 14, minute: 48 });
        // día fuera de rango: el 32/12 es el 1/1 del año siguiente
        assert_eq!(ba.parts(ba.at(2026, 12, 32, 0, 5)), LocalTime { year: 2027, month: 1, day: 1, weekday: 5, hour: 0, minute: 5 });
        assert_eq!(ba.parts(ba.at(2024, 3, 0, 23, 0)).day, 29); // 2024 fue bisiesto
    }

    #[test]
    fn la_zona_del_sistema_es_coherente() {
        let z = SystemZone;
        let now = (crate::js::now_ms() / 60_000.0).floor() * 60_000.0;
        let p = z.parts(now);
        assert_eq!(z.at(p.year, p.month, p.day as i32, p.hour, p.minute), now);
    }
}
