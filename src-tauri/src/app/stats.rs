//! Port of `src/main/core/stats.ts` + `statsDaily.ts`: the pure rules over the
//! stored JSON. Unknown keys are kept, like the TS spread of the parsed file.

use chrono::{Local, TimeZone};
use serde::Deserialize;
use serde_json::{json, Map, Value};

pub const RETENTION_DAYS: i64 = 180;

/// "YYYY-MM-DD" in local time, so days match the user's calendar.
pub fn local_date_key(ts: i64) -> String {
    Local
        .timestamp_millis_opt(ts)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn clamp_int(v: Option<&Value>) -> i64 {
    let n = v.and_then(num).unwrap_or(0.0).floor();
    if n.is_finite() {
        (n as i64).max(0)
    } else {
        0
    }
}

/// `Number(v) || 0` for the JSON shapes that can appear.
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok().or(s.trim().is_empty().then_some(0.0)),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

fn is_date_key(k: &str) -> bool {
    let b = k.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

pub fn normalize_daily(input: Option<&Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(Value::Object(map)) = input else {
        return out;
    };
    for (k, v) in map {
        if !is_date_key(k) || !v.is_object() {
            continue;
        }
        let minutes = clamp_int(v.get("minutes"));
        let claims = clamp_int(v.get("claims"));
        if minutes > 0 || claims > 0 {
            out.insert(k.clone(), json!({"minutes": minutes, "claims": claims}));
        }
    }
    out
}

fn add_to_daily(daily: &mut Map<String, Value>, now: i64, minutes: f64, claims: i64) {
    let key = local_date_key(now);
    let cur = daily.get(&key);
    let m = clamp_int(cur.and_then(|c| c.get("minutes"))) + (minutes.floor() as i64).max(0);
    let c = clamp_int(cur.and_then(|c| c.get("claims"))) + claims.max(0);
    daily.insert(key, json!({"minutes": m, "claims": c}));
}

fn prune_daily(daily: &mut Map<String, Value>, now: i64) {
    let cutoff = local_date_key(now - RETENTION_DAYS * 86_400_000);
    daily.retain(|k, _| k.as_str() >= cutoff.as_str());
}

fn normalize_claims_by_game(input: Option<&Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(Value::Object(map)) = input else {
        return out;
    };
    for (k, v) in map {
        let name = k.trim();
        if name.is_empty() {
            continue;
        }
        let count = num(v).unwrap_or(0.0).max(0.0);
        if count > 0.0 {
            out.insert(name.to_string(), jnum(count));
        }
    }
    out
}

/// Whole numbers as JSON integers, like `JSON.stringify` writes them.
fn jnum(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9e15 {
        json!(x as i64)
    } else {
        json!(x)
    }
}

fn non_negative(v: Option<&Value>) -> f64 {
    v.and_then(num).unwrap_or(0.0).max(0.0)
}

fn defaults(now: i64) -> Map<String, Value> {
    let Value::Object(m) = json!({
        "totalMinutes": 0, "totalClaims": 0, "lastReset": now,
        "claimsByGame": {}, "daily": {}
    }) else {
        unreachable!()
    };
    m
}

/// `parseStats`, applied to whatever `JsonStore::load` returned.
pub fn parse_stats(stored: Option<&Value>, now: i64) -> Value {
    let mut out = defaults(now);
    let Some(Value::Object(parsed)) = stored else {
        return Value::Object(out);
    };
    for (k, v) in parsed {
        out.insert(k.clone(), v.clone());
    }
    out.insert(
        "totalMinutes".into(),
        jnum(non_negative(parsed.get("totalMinutes"))),
    );
    out.insert(
        "totalClaims".into(),
        jnum(non_negative(parsed.get("totalClaims"))),
    );
    let last_reset = parsed
        .get("lastReset")
        .filter(|v| v.is_number())
        .cloned()
        .unwrap_or(json!(now));
    out.insert("lastReset".into(), last_reset);
    out.insert(
        "claimsByGame".into(),
        Value::Object(normalize_claims_by_game(parsed.get("claimsByGame"))),
    );
    out.insert(
        "daily".into(),
        Value::Object(normalize_daily(parsed.get("daily"))),
    );
    Value::Object(out)
}

/// `stats/save`: shallow merge with the same field rules.
pub fn save_patch(current: Value, patch: &Value, now: i64) -> Value {
    let Value::Object(mut cur) = parse_stats(Some(&current), now) else {
        unreachable!()
    };
    let Some(p) = patch.as_object() else {
        return Value::Object(cur);
    };
    let pick = |k: &str, cur: &Map<String, Value>| p.get(k).or(cur.get(k)).cloned();
    let total_minutes = non_negative(pick("totalMinutes", &cur).as_ref());
    let total_claims = non_negative(pick("totalClaims", &cur).as_ref());
    let last_reset = p
        .get("lastReset")
        .filter(|v| v.is_number())
        .or(cur.get("lastReset"))
        .cloned();
    let claims_by_game = match p.get("claimsByGame") {
        Some(v) => Value::Object(normalize_claims_by_game(Some(v))),
        None => cur.get("claimsByGame").cloned().unwrap_or(json!({})),
    };
    let daily = match p.get("daily") {
        Some(v) => Value::Object(normalize_daily(Some(v))),
        None => cur.get("daily").cloned().unwrap_or(json!({})),
    };
    for (k, v) in p {
        cur.insert(k.clone(), v.clone());
    }
    cur.insert("totalMinutes".into(), jnum(total_minutes));
    cur.insert("totalClaims".into(), jnum(total_claims));
    if let Some(r) = last_reset {
        cur.insert("lastReset".into(), r);
    }
    cur.insert("claimsByGame".into(), claims_by_game);
    cur.insert("daily".into(), daily);
    Value::Object(cur)
}

#[derive(Debug, Default, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StatsDelta {
    pub minutes: Option<f64>,
    pub claims: Option<f64>,
    pub last_drop_title: Option<String>,
    pub last_game: Option<String>,
}

/// `stats/bump`.
pub fn bump(current: Value, delta: &StatsDelta, now: i64) -> Value {
    let Value::Object(mut cur) = parse_stats(Some(&current), now) else {
        unreachable!()
    };
    let minutes = delta.minutes.unwrap_or(0.0).max(0.0);
    let claims = delta.claims.unwrap_or(0.0).max(0.0);
    let mut by_game = cur
        .get("claimsByGame")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    if claims > 0.0 {
        if let Some(game) = delta.last_game.as_deref().map(str::trim) {
            if !game.is_empty() {
                let prev = by_game.get(game).and_then(num).unwrap_or(0.0);
                by_game.insert(game.to_string(), jnum((prev + claims).max(0.0)));
            }
        }
    }
    let total_minutes = non_negative(cur.get("totalMinutes")) + minutes;
    let total_claims = non_negative(cur.get("totalClaims")) + claims;
    cur.insert("totalMinutes".into(), jnum(total_minutes));
    cur.insert("totalClaims".into(), jnum(total_claims));
    if minutes > 0.0 {
        cur.insert("lastMinuteAt".into(), json!(now));
    }
    if claims > 0.0 {
        cur.insert("lastClaimAt".into(), json!(now));
    }
    if let Some(t) = &delta.last_drop_title {
        cur.insert("lastDropTitle".into(), json!(t));
    }
    if let Some(g) = &delta.last_game {
        cur.insert("lastGame".into(), json!(g));
    }
    cur.insert("claimsByGame".into(), Value::Object(by_game));
    let mut daily = normalize_daily(cur.get("daily"));
    add_to_daily(&mut daily, now, minutes, claims.floor() as i64);
    prune_daily(&mut daily, now);
    cur.insert("daily".into(), Value::Object(daily));
    Value::Object(cur)
}

/// `stats/reset`.
pub fn reset(now: i64) -> Value {
    Value::Object(defaults(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_765_000_000_000;

    #[test]
    fn parse_keeps_unknown_keys_and_cleans_numbers() {
        let v = parse_stats(
            Some(&json!({"totalMinutes": -3, "totalClaims": "4", "extra": 1,
                "claimsByGame": {" ": 2, "A": 0, "B": 2},
                "daily": {"2026-01-01": {"minutes": 2.7, "claims": 0}, "bad": {"minutes": 1}}})),
            NOW,
        );
        assert_eq!(v["totalMinutes"], json!(0));
        assert_eq!(v["totalClaims"], json!(4));
        assert_eq!(v["extra"], json!(1));
        assert_eq!(v["lastReset"], json!(NOW));
        assert_eq!(v["claimsByGame"], json!({"B": 2}));
        assert_eq!(
            v["daily"],
            json!({"2026-01-01": {"minutes": 2, "claims": 0}})
        );
    }

    #[test]
    fn bump_counts_minutes_claims_and_the_day() {
        let v = bump(
            json!({"totalMinutes": 10, "totalClaims": 1, "claimsByGame": {"A": 1}}),
            &StatsDelta {
                minutes: Some(1.0),
                claims: Some(1.0),
                last_drop_title: Some("Hat".into()),
                last_game: Some("A".into()),
            },
            NOW,
        );
        assert_eq!(v["totalMinutes"], json!(11));
        assert_eq!(v["totalClaims"], json!(2));
        assert_eq!(v["claimsByGame"]["A"], json!(2));
        assert_eq!(v["lastClaimAt"], json!(NOW));
        assert_eq!(v["lastMinuteAt"], json!(NOW));
        assert_eq!(v["lastDropTitle"], json!("Hat"));
        let day = local_date_key(NOW);
        assert_eq!(v["daily"][&day], json!({"minutes": 1, "claims": 1}));
    }

    #[test]
    fn bump_prunes_old_days() {
        let old = local_date_key(NOW - 200 * 86_400_000);
        let v = bump(
            json!({"daily": {old.clone(): {"minutes": 5, "claims": 0}}}),
            &StatsDelta {
                minutes: Some(1.0),
                ..Default::default()
            },
            NOW,
        );
        assert!(v["daily"].get(&old).is_none());
    }

    #[test]
    fn save_patch_merges_and_normalizes() {
        let v = save_patch(
            json!({"totalMinutes": 5, "lastReset": 1}),
            &json!({"totalClaims": 3, "claimsByGame": {"A": -1}}),
            NOW,
        );
        assert_eq!(v["totalMinutes"], json!(5));
        assert_eq!(v["totalClaims"], json!(3));
        assert_eq!(v["lastReset"], json!(1));
        assert_eq!(v["claimsByGame"], json!({}));
    }

    #[test]
    fn date_keys() {
        assert!(is_date_key("2026-12-16"));
        assert!(!is_date_key("2026-1-16x"));
    }
}
