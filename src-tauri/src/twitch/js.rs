//! Small helpers that read `serde_json::Value` with the same loose rules the
//! TypeScript code used (`?.`, `Number(x)`, `typeof x === "string"`).
//!
//! Twitch's GQL answers change shape now and then, and the Electron code was
//! written to tolerate that. Reading through these helpers instead of strict
//! serde structs keeps that tolerance, so the port behaves the same on odd data.

use serde_json::Value;

/// `value?.a?.b?.c` — follows object keys; `None` as soon as one is missing or null.
pub fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = value;
    for key in path {
        cur = cur.as_object()?.get(*key)?;
    }
    if cur.is_null() {
        None
    } else {
        Some(cur)
    }
}

/// `typeof v === "string" ? v : undefined`.
pub fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    at(value, path)?.as_str()
}

/// A string field, trimmed; `None` when missing or blank.
pub fn trimmed<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    str_at(value, path).map(str::trim).filter(|s| !s.is_empty())
}

/// An array field, or an empty slice.
pub fn arr<'a>(value: &'a Value, path: &[&str]) -> &'a [Value] {
    at(value, path)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// JavaScript `Number(x)` for JSON values. `None` stands for `NaN`.
/// (`undefined` is handled by callers: a missing field is `None` here too.)
pub fn js_number(value: Option<&Value>) -> Option<f64> {
    match value {
        None => None,
        Some(Value::Null) => Some(0.0),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f64>().ok().filter(|n| n.is_finite())
            }
        }
        Some(Value::Array(a)) => match a.as_slice() {
            [] => Some(0.0),
            [one] => js_number(Some(one)),
            _ => None,
        },
        Some(Value::Object(_)) => None,
    }
}

/// JavaScript truthiness (`!!x`) for an optional JSON value.
pub fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `Number(x) || 0` for a field that may be missing.
pub fn number_or_zero(value: Option<&Value>) -> f64 {
    js_number(value).unwrap_or(0.0)
}

/// `isTruthyFlag`: `true`, `1`, or the strings "true" / "1" / "yes".
pub fn is_truthy_flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        Some(Value::String(s)) => {
            let n = s.trim().to_ascii_lowercase();
            n == "true" || n == "1" || n == "yes"
        }
        _ => false,
    }
}

/// `Date.parse` for the ISO timestamps Twitch sends. Milliseconds since epoch.
pub fn parse_iso_ms(value: Option<&str>) -> Option<i64> {
    let v = value?.trim();
    if v.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(v)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// Format a whole number the way JS prints it (`60`, not `60.0`).
pub fn num_to_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        Value::from(n as i64)
    } else {
        Value::from(n)
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_follows_js_rules() {
        assert_eq!(js_number(None), None);
        assert_eq!(js_number(Some(&json!(null))), Some(0.0));
        assert_eq!(js_number(Some(&json!(""))), Some(0.0));
        assert_eq!(js_number(Some(&json!(" 12 "))), Some(12.0));
        assert_eq!(js_number(Some(&json!("abc"))), None);
        assert_eq!(js_number(Some(&json!(true))), Some(1.0));
        assert_eq!(js_number(Some(&json!({}))), None);
    }

    #[test]
    fn truthy_flag_matches_ts() {
        assert!(is_truthy_flag(Some(&json!(true))));
        assert!(is_truthy_flag(Some(&json!(1))));
        assert!(is_truthy_flag(Some(&json!(" YES "))));
        assert!(!is_truthy_flag(Some(&json!(2))));
        assert!(!is_truthy_flag(Some(&json!("no"))));
        assert!(!is_truthy_flag(None));
    }

    #[test]
    fn path_access_treats_null_as_missing() {
        let v = json!({"a": {"b": null, "c": "x"}});
        assert!(at(&v, &["a", "b"]).is_none());
        assert_eq!(str_at(&v, &["a", "c"]), Some("x"));
        assert!(at(&v, &["a", "c", "d"]).is_none());
    }

    #[test]
    fn parses_twitch_timestamps() {
        assert_eq!(parse_iso_ms(Some("1970-01-01T00:00:01Z")), Some(1000));
        assert_eq!(parse_iso_ms(Some("1970-01-01T00:00:01.500Z")), Some(1500));
        assert_eq!(parse_iso_ms(Some("not a date")), None);
        assert_eq!(parse_iso_ms(None), None);
    }
}
