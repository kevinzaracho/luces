//! Cálculos puros, sin red ni estado: colores, sol y luz natural.

pub mod cct;
pub mod colour;
pub mod daylight;
pub mod solar;

/// `expect(a).toBeCloseTo(b, digits)` de vitest: |a - b| < 10^-digits / 2.
#[cfg(test)]
pub(crate) fn close_to(a: f64, b: f64, digits: f64) -> bool {
    (a - b).abs() < 10f64.powf(-digits) / 2.0
}

/// `Date.parse` para fechas ISO en UTC como "2026-06-21T12:00:00Z" (sólo para los tests).
#[cfg(test)]
pub(crate) fn iso_ms(iso: &str) -> f64 {
    let n = |a: usize, b: usize| iso[a..b].parse::<i64>().expect("fecha ISO");
    let (y, m, d) = (n(0, 4), n(5, 7), n(8, 10));
    let (hh, mm, ss) = (n(11, 13), n(14, 16), n(17, 19));
    // Días desde 1970-01-01 (algoritmo de Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    ((days * 86400 + hh * 3600 + mm * 60 + ss) * 1000) as f64
}

#[cfg(test)]
mod tests {
    #[test]
    fn convierte_fechas_iso() {
        assert_eq!(super::iso_ms("1970-01-01T00:00:00Z"), 0.0);
        assert_eq!(super::iso_ms("2026-08-25T10:25:00Z"), 1787653500000.0);
    }
}
