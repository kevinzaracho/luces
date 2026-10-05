//! HSV ↔ formato de color de Tuya, e interpolación.

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// h 0-360, s 0-1, v 0-1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hsv {
    pub h: f64,
    pub s: f64,
    pub v: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourVersion {
    V1,
    V2,
}

impl ColourVersion {
    /// `colour_data_v2` usa el formato v2; `colour_data`, el v1.
    pub fn of_code(code: &str) -> Self {
        if code.ends_with("_v2") { Self::V2 } else { Self::V1 }
    }
}

pub fn hsv_to_rgb(Hsv { h, s, v }: Hsv) -> [f64; 3] {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [js::round((r + m) * 255.0), js::round((g + m) * 255.0), js::round((b + m) * 255.0)]
}

pub fn rgb_to_hsv(r: f64, g: f64, b: f64) -> Hsv {
    let (rr, gg, bb) = (r / 255.0, g / 255.0, b / 255.0);
    let max = rr.max(gg).max(bb);
    let min = rr.min(gg).min(bb);
    let d = max - min;
    let mut h = 0.0;
    if d != 0.0 {
        h = if max == rr {
            60.0 * (((gg - bb) / d) % 6.0)
        } else if max == gg {
            60.0 * ((bb - rr) / d + 2.0)
        } else {
            60.0 * ((rr - gg) / d + 4.0)
        };
    }
    if h < 0.0 {
        h += 360.0;
    }
    Hsv { h, s: if max != 0.0 { d / max } else { 0.0 }, v: max }
}

/// `Math.round(n).toString(16).padStart(w, '0')`.
fn hex(n: f64, width: usize) -> String {
    let r = js::round(n);
    let digits = if r < 0.0 { format!("-{:x}", (-r) as u64) } else { format!("{:x}", r as u64) };
    format!("{digits:0>width$}")
}

/// v2: hhhhssssvvvv (h 0-360, s 0-1000, v 0-1000). v1: rrggbbhhhhssvv.
pub fn encode_colour(version: ColourVersion, Hsv { h, s, v }: Hsv) -> String {
    let hh = ((js::round(h) % 360.0) + 360.0) % 360.0;
    match version {
        ColourVersion::V2 => hex(hh, 4) + &hex(s * 1000.0, 4) + &hex(v * 1000.0, 4),
        ColourVersion::V1 => {
            let [r, g, b] = hsv_to_rgb(Hsv { h: hh, s, v });
            hex(r, 2) + &hex(g, 2) + &hex(b, 2) + &hex(hh, 4) + &hex(s * 255.0, 2) + &hex(v * 255.0, 2)
        }
    }
}

/// Lee el color que reporta el foco; `None` si el formato no se entiende.
pub fn decode_colour(version: ColourVersion, raw: &Value) -> Option<Hsv> {
    let Value::String(raw) = raw else { return None };
    if raw.starts_with('{') {
        let j: Value = serde_json::from_str(raw).ok()?;
        let field = |k: &str| match j.get(k) {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
            Some(other) => js::number(Some(other)),
            None => f64::NAN,
        };
        return Some(Hsv { h: field("h"), s: field("s") / 1000.0, v: field("v") / 1000.0 });
    }
    let len = raw.chars().count();
    let part = |a: usize, b: usize| js::parse_int_hex(&raw.chars().skip(a).take(b - a).collect::<String>());
    if version == ColourVersion::V2 && len >= 12 {
        return Some(Hsv { h: part(0, 4), s: part(4, 8) / 1000.0, v: part(8, 12) / 1000.0 });
    }
    if len >= 14 {
        return Some(Hsv { h: part(6, 10), s: part(10, 12) / 255.0, v: part(12, 14) / 255.0 });
    }
    None
}

/// Interpola dos HSV por el camino corto del hue.
pub fn lerp_hsv(a: Hsv, b: Hsv, t: f64) -> Hsv {
    let mut dh = b.h - a.h;
    if dh > 180.0 {
        dh -= 360.0;
    }
    if dh < -180.0 {
        dh += 360.0;
    }
    Hsv { h: (a.h + dh * t + 360.0) % 360.0, s: a.s + (b.s - a.s) * t, v: a.v + (b.v - a.v) * t }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codifica_en_los_dos_formatos() {
        let naranja = Hsv { h: 24.0, s: 0.95, v: 0.3 };
        assert_eq!(encode_colour(ColourVersion::V2, naranja), "001803b6012c");
        assert_eq!(encode_colour(ColourVersion::V1, Hsv { h: 0.0, s: 1.0, v: 1.0 }), "ff00000000ffff");
        // el hue da la vuelta
        assert_eq!(encode_colour(ColourVersion::V2, Hsv { h: 360.0, s: 1.0, v: 1.0 }), "000003e803e8");
    }

    #[test]
    fn decodifica_lo_que_codifica() {
        let c = Hsv { h: 200.0, s: 0.5, v: 0.75 };
        let back = decode_colour(ColourVersion::V2, &json!(encode_colour(ColourVersion::V2, c))).unwrap();
        assert_eq!(back, c);
        assert!(decode_colour(ColourVersion::V2, &json!(42)).is_none());
        assert!(decode_colour(ColourVersion::V2, &json!("abc")).is_none());
    }

    #[test]
    fn interpola_por_el_camino_corto() {
        let r = lerp_hsv(Hsv { h: 350.0, s: 1.0, v: 1.0 }, Hsv { h: 10.0, s: 1.0, v: 1.0 }, 0.5);
        assert!(r.h.abs() < 1e-9 || (r.h - 360.0).abs() < 1e-9);
    }
}
