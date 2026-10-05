//! Semántica de JavaScript donde importa.
//!
//! El front está en TypeScript y los archivos de config los escribió el server Node, así que
//! hay detalles de JS que se respetan a propósito:
//!  - JSON sin distinción entero/flotante: `45.0` sale como `45`, igual que `JSON.stringify`.
//!  - Orden de claves de los objetos: las claves que son índices numéricos ("20", "21"…) van
//!    primero y en orden numérico. No es cosmético: el foco toma el último DP del paquete como
//!    modo, y en Node los DPs siempre viajaban ordenados por número.
//!  - `Boolean(x)`, `Number(x)`, `String(x)` y `Math.round` para sanear entradas de la API.

use serde::Serialize;
use serde_json::{Map, Number, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// `Date.now()`: milisegundos desde la época, como número de JS.
pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// `Boolean(x)`.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `Boolean(x)` para un campo que puede no estar (`undefined` es falso).
pub fn truthy_opt(v: Option<&Value>) -> bool {
    v.is_some_and(truthy)
}

/// El operando izquierdo de `??`: `None` si falta o es `null`.
pub fn nullish(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}

/// `Math.round`: los empates van hacia +∞ (`Math.round(-2.5) === -2`), no lejos del cero.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// Un número de JS como texto (`String(5)` es "5", no "5.0").
pub fn num_string(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if x.fract() == 0.0 && x.abs() < 1e21 {
        format!("{x:.0}")
    } else {
        format!("{x}")
    }
}

/// `String(x)` para un valor JSON.
pub fn string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map(num_string).unwrap_or_else(|| n.to_string()),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| if x.is_null() { String::new() } else { string(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `Number(x)`. `None` es `undefined` (da NaN; `null` da 0).
pub fn number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_to_number(s),
        Some(Value::Array(a)) => match a.as_slice() {
            [] => 0.0,
            [x] => number(Some(&Value::String(string(x)))),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// `typeof v === 'number' && Number.isFinite(v)`.
pub fn finite_number(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()),
        _ => None,
    }
}

/// Conversión de texto a número de JS (StringToNumber).
pub fn string_to_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = t.strip_prefix(prefix) {
            return u128::from_str_radix(digits, radix).map(|n| n as f64).unwrap_or(f64::NAN);
        }
    }
    // Rust acepta "inf" y "nan"; JS no.
    let valid = t.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'));
    if !valid {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// `parseInt(s, 16)`: toma el prefijo hexadecimal más largo; sin dígitos da NaN.
pub fn parse_int_hex(s: &str) -> f64 {
    let t = s.trim_start();
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    let digits: String = t.chars().take_while(char::is_ascii_hexdigit).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let n = digits.chars().fold(0.0, |acc, c| acc * 16.0 + f64::from(c.to_digit(16).unwrap_or(0)));
    if neg { -n } else { n }
}

/// Las claves de objeto que JS considera índices de array ("0", "20", "210"; no "020").
fn array_index(k: &str) -> Option<u32> {
    if k.is_empty() || (k.len() > 1 && k.starts_with('0')) || !k.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    k.parse::<u32>().ok().filter(|&n| n != u32::MAX)
}

/// Reordena las claves como lo haría un objeto de JS: índices numéricos primero, en orden
/// numérico; el resto, en orden de inserción.
pub fn js_order<V>(map: &mut indexmap::IndexMap<String, V>) {
    map.sort_by_cached_key(|k, _| match array_index(k) {
        Some(n) => (0u8, n),
        None => (1u8, 0),
    });
}

/// Lo mismo para un objeto JSON.
pub fn js_order_object(map: &mut Map<String, Value>) {
    let mut entries: indexmap::IndexMap<String, Value> = std::mem::take(map).into_iter().collect();
    js_order(&mut entries);
    map.extend(entries);
}

/// Las entradas de un objeto en el orden en que las recorre `Object.entries`.
pub fn entries(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut out: Vec<_> = map.iter().collect();
    out.sort_by_cached_key(|(k, _)| match array_index(k) {
        Some(n) => (0u8, n),
        None => (1u8, 0),
    });
    out
}

/// Normaliza los números como `JSON.stringify`: un flotante entero se escribe sin decimales.
pub fn normalize(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            if let Some(f) = n.as_f64()
                && f.fract() == 0.0
                && f.abs() <= 9_007_199_254_740_991.0
            {
                *v = Value::Number(Number::from(f as i64));
            }
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Object(o) => o.values_mut().for_each(normalize),
        _ => {}
    }
}

/// Serializa a JSON con los números como los escribe JS.
pub fn to_value<T: Serialize + ?Sized>(t: &T) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    normalize(&mut v);
    v
}

/// `JSON.stringify(x)`.
pub fn stringify<T: Serialize + ?Sized>(t: &T) -> String {
    to_value(t).to_string()
}

/// `JSON.stringify(x, null, 2)`.
pub fn stringify_pretty<T: Serialize + ?Sized>(t: &T) -> String {
    serde_json::to_string_pretty(&to_value(t)).unwrap_or_else(|_| "null".into())
}

/// `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Un valor de `URLSearchParams` (application/x-www-form-urlencoded).
pub fn form_urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"*-._".contains(&b) {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redondea_como_math_round() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(-2.6), -3.0);
        assert_eq!(round(0.49), 0.0);
        assert_eq!(round(123.5), 124.0);
    }

    #[test]
    fn numeros_y_textos_como_js() {
        assert_eq!(num_string(5.0), "5");
        assert_eq!(num_string(-34.65), "-34.65");
        assert_eq!(string(&json!(12345)), "12345");
        assert_eq!(string(&json!({"a": 1})), "[object Object]");
        assert_eq!(number(Some(&json!("400"))), 400.0);
        assert_eq!(number(Some(&json!(null))), 0.0);
        assert!(number(None).is_nan());
        assert!(number(Some(&json!("abc"))).is_nan());
        assert!(string_to_number("inf").is_nan());
        assert_eq!(parse_int_hex("03e8"), 1000.0);
        assert_eq!(parse_int_hex("1g"), 1.0);
        assert!(parse_int_hex("zz").is_nan());
    }

    #[test]
    fn verdad_como_boolean() {
        for v in [json!(0), json!(""), json!(null), json!(false)] {
            assert!(!truthy(&v));
        }
        for v in [json!(1), json!("false"), json!([]), json!({}), json!(true)] {
            assert!(truthy(&v));
        }
    }

    #[test]
    fn ordena_claves_como_un_objeto_de_js() {
        let mut m: Map<String, Value> = serde_json::from_str(r#"{"24":1,"b":2,"210":3,"20":4,"a":5,"020":6}"#).unwrap();
        js_order_object(&mut m);
        let keys: Vec<_> = m.keys().map(String::as_str).collect();
        assert_eq!(keys, ["20", "24", "210", "b", "a", "020"]);
    }

    #[test]
    fn json_sin_punto_cero() {
        assert_eq!(stringify(&json!({"a": 45.0, "b": 0.5, "c": [1.0, f64::NAN]})), r#"{"a":45,"b":0.5,"c":[1,null]}"#);
    }

    #[test]
    fn codifica_urls_como_js() {
        assert_eq!(encode_uri_component("San José, BA"), "San%20Jos%C3%A9%2C%20BA");
        assert_eq!(form_urlencode("a+b/c= d"), "a%2Bb%2Fc%3D+d");
    }
}
