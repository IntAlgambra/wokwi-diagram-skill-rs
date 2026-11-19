//! Helpers that reproduce JavaScript number/string semantics, so the output matches the
//! original Node renderer byte for byte.

use serde_json::Value;

/// JS `Math.round`: rounds .5 toward +infinity.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `Math.round(v * 100) / 100`
pub fn round2(v: f64) -> f64 {
    js_round(v * 100.0) / 100.0
}

/// JS `${number}` for the magnitudes used here.
pub fn fmt_num(v: f64) -> String {
    if v == 0.0 {
        "0".to_string()
    } else if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else if v.is_infinite() {
        if v > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else {
        format!("{}", v)
    }
}

/// JS `x.toFixed(d)`. Rust rounds exact decimal ties to even; JS rounds them away from zero.
pub fn js_fixed(v: f64, d: usize) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    // A tie at `d` decimals is a dyadic value with exactly d+1 decimals ending in 5.
    let long = format!("{:.*}", d + 20, v);
    let frac = long.split('.').nth(1).unwrap_or("");
    let tie = frac.as_bytes().get(d) == Some(&b'5') && frac[d + 1..].bytes().all(|c| c == b'0');
    if tie {
        let nudge = 0.5 * 10f64.powi(-(d as i32 + 1));
        format!("{:.*}", d, v + nudge.copysign(v))
    } else {
        format!("{:.*}", d, v)
    }
}

/// JS `+(v).toFixed(d)`
pub fn to_fixed(v: f64, d: usize) -> f64 {
    js_fixed(v, d).parse().unwrap()
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// JSON number that prints without `.0` when integral, like JS.
pub fn num(v: f64) -> Value {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9e15 {
        Value::from(v as i64)
    } else {
        Value::from(v)
    }
}

/// JS `String(v)` for JSON values.
pub fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map(fmt_num).unwrap_or_else(|| n.to_string()),
        other => other.to_string(),
    }
}

/// JS truthiness (`!!v`).
pub fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// JS `Number(v) || 0` for JSON values (numbers, numeric strings, booleans).
pub fn js_number_or_zero(v: Option<&Value>) -> f64 {
    let x = match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => parse_js_number(s),
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        _ => 0.0,
    };
    if x == 0.0 || x.is_nan() { 0.0 } else { x }
}

/// JS `Number(string)` for decimal input; NaN when not numeric.
fn parse_js_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t.trim_start_matches(['+', '-']) {
        "Infinity" => {
            return if t.starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        r if r.is_empty()
            || !r
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')) =>
        {
            return f64::NAN;
        }
        _ => {}
    }
    t.parse().unwrap_or(f64::NAN)
}

/// JS `parseFloat(s)`: longest numeric prefix, NaN when there is none.
pub fn js_parse_float(s: &str) -> f64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    if t[i..].starts_with("Infinity") {
        return if t.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut mantissa = i > digits_start;
    if i < b.len() && b[i] == b'.' {
        let j = i + 1;
        let mut k = j;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > j || mantissa {
            mantissa = true;
            i = k;
        }
    }
    if !mantissa {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut k = i + 1;
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
            k += 1;
        }
        let e0 = k;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > e0 {
            i = k;
        }
    }
    t[..i].parse().unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_matches_js() {
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(fmt_num(round2(-0.005)), "0");
        assert_eq!(fmt_num(100.0), "100");
        assert_eq!(fmt_num(-92.7), "-92.7");
        assert_eq!(fmt_num(-0.0), "0");
    }

    #[test]
    fn to_fixed_rounds_ties_away_from_zero() {
        assert_eq!(js_fixed(0.125, 2), "0.13");
        assert_eq!(js_fixed(-0.125, 2), "-0.13");
        assert_eq!(js_fixed(1.005, 2), "1.00"); // 1.005 is below the tie in binary
        assert_eq!(js_fixed(23.8, 2), "23.80");
    }

    #[test]
    fn parse_float_takes_prefix() {
        assert_eq!(js_parse_float("2.5x"), 2.5);
        assert_eq!(js_parse_float(" 3"), 3.0);
        assert!(js_parse_float("x").is_nan());
        assert_eq!(js_number_or_zero(Some(&Value::from(" 12 "))), 12.0);
        assert_eq!(js_number_or_zero(Some(&Value::from("abc"))), 0.0);
    }
}
