//! Pure helpers that turn Twitch's drop-campaign GQL data into DropPilot's
//! inventory and campaign shapes.
//!
//! Campaign and drop nodes stay `serde_json::Value` (see `js.rs` for why).

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::{json, Map, Value};

use super::js::{
    arr, at, is_truthy_flag, js_number, js_truthy, num_to_value, parse_iso_ms, str_at, trimmed,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InventoryStatus {
    #[default]
    Locked,
    Progress,
    Claimed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignDropInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub required_minutes: f64,
    pub earned_minutes: f64,
    pub status: InventoryStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignInfo {
    pub id: String,
    pub name: String,
    pub game: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_link_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drops: Option<Vec<CampaignDropInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_account_connected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    pub is_active: bool,
    pub has_unclaimed_drops: bool,
}

/// Display name of a campaign's game: `displayName`, else `name` (the Inventory query
/// only returns `name`), else "".
pub fn campaign_game_name(game: Option<&Value>) -> String {
    let Some(game) = game else {
        return String::new();
    };
    for key in ["displayName", "name"] {
        if let Some(v) = trimmed(game, &[key]) {
            return v.to_string();
        }
    }
    String::new()
}

pub fn pick_required_minutes(drop: &Value) -> f64 {
    match js_number(drop.get("requiredMinutesWatched")) {
        Some(v) if v > 0.0 => v,
        _ => 0.0,
    }
}

fn is_campaign_active(starts_at: Option<&str>, ends_at: Option<&str>, now: i64) -> bool {
    if let Some(start) = parse_iso_ms(starts_at) {
        if now < start {
            return false;
        }
    }
    if let Some(end) = parse_iso_ms(ends_at) {
        if now > end {
            return false;
        }
    }
    true
}

pub fn persisted_query(operation_name: &str, sha: &str, variables: Value) -> Value {
    json!({
        "operationName": operation_name,
        "extensions": { "persistedQuery": { "version": 1, "sha256Hash": sha } },
        "variables": variables,
    })
}

pub const DROP_CAMPAIGN_DETAILS_HASH: &str =
    "039277bf98f3130929262cc7c6efd9c141ca3749cb6dca442fc8ead9a53f77c1";

/// Whether a campaign still needs a DropCampaignDetails lookup. Inventory campaigns
/// already carry their drops; dashboard campaigns carry none. Expired ones are skipped.
pub fn needs_campaign_details(node: Option<&Value>) -> bool {
    let Some(node) = node else { return false };
    if !js_truthy(node.get("id")) {
        return false;
    }
    if node.get("timeBasedDrops").is_some_and(Value::is_array) {
        return false;
    }
    str_at(node, &["status"]).unwrap_or("").to_uppercase() != "EXPIRED"
}

/// One DropCampaignDetails query per campaign id. `channelLogin` must be the numeric
/// user id: with the login name Twitch answers `{ user: null }` for every campaign.
pub fn campaign_details_queries(campaign_ids: &[String], user_id: &str) -> Vec<Value> {
    campaign_ids
        .iter()
        .map(|id| {
            persisted_query(
                "DropCampaignDetails",
                DROP_CAMPAIGN_DETAILS_HASH,
                json!({ "channelLogin": user_id, "dropID": id }),
            )
        })
        .collect()
}

/// Merges DropCampaignDetails responses into `campaigns` (in place). Returns how many
/// campaigns received details. Unknown campaigns and `user: null` answers are ignored.
pub fn merge_campaign_details(campaigns: &mut HashMap<String, Value>, responses: &Value) -> usize {
    let list: Vec<&Value> = match responses {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut merged = 0;
    for res in list {
        let Some(node) = at(res, &["data", "user", "dropCampaign"]) else {
            continue;
        };
        let Some(id) = str_at(node, &["id"]).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(base) = campaigns.get(id) else {
            continue;
        };
        let next = merge_primary_data(Some(base), Some(node), &mut Vec::new());
        campaigns.insert(id.to_string(), next.unwrap_or(Value::Null));
        merged += 1;
    }
    merged
}

/// Sub-based drop whose subscription requirement isn't met yet.
pub fn is_unmet_subscription_drop(drop: &Value) -> bool {
    let required = js_number(drop.get("requiredSubs")).unwrap_or(0.0);
    if required <= 0.0 {
        return false;
    }
    let current = js_number(at(drop, &["self", "currentSubs"])).unwrap_or(0.0);
    current < required
}

/// A finished drop stays claimable for 24h after the campaign ends.
pub fn is_within_claim_window(ends_at: Option<&str>, now: i64) -> bool {
    match parse_iso_ms(ends_at) {
        None => true,
        Some(end) => now < end + 24 * 60 * 60 * 1000,
    }
}

pub fn precondition_drop_ids(drop: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let Some(list) = drop.get("preconditionDrops").and_then(Value::as_array) else {
        return ids;
    };
    for entry in list {
        let raw = match entry {
            Value::String(s) => Some(s.as_str()),
            other => str_at(other, &["id"]),
        };
        if let Some(id) = raw.map(str::trim).filter(|s| !s.is_empty()) {
            if seen.insert(id.to_string()) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

fn dedupe(list: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    list.into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct BlockingInput<'a> {
    pub linked: bool,
    pub campaign_not_started: bool,
    pub campaign_expired: bool,
    pub missing_prerequisite_drop_ids: &'a [String],
    /// `drop.self.hasPreconditionsMet`; only an explicit `false` counts.
    pub has_preconditions_met: Option<&'a Value>,
    pub progress_done: bool,
    pub drop_instance_id: Option<&'a str>,
    pub within_claim_window: bool,
    pub is_claimed: bool,
    pub subscription_required: bool,
}

/// Whether a hint blocks the drop (`InventoryItem::blocked`); a missing instance id
/// and an unlinked account do not.
pub fn is_blocking_hint(hint: &str) -> bool {
    hint != "missing_drop_instance_id" && hint != "account_not_linked"
}

pub fn blocking_reason_hints(i: &BlockingInput) -> Vec<String> {
    if i.is_claimed {
        return vec![];
    }
    let mut reasons: Vec<String> = Vec::new();
    if !i.linked {
        reasons.push("account_not_linked".into());
    }
    if i.campaign_not_started {
        reasons.push("campaign_not_started".into());
    }
    // Expiry only blocks earning more minutes; claiming has its own 24h window below.
    if i.campaign_expired && !i.progress_done {
        reasons.push("campaign_expired".into());
    }
    if !i.missing_prerequisite_drop_ids.is_empty() {
        reasons.push(format!(
            "missing_prerequisite_drops:{}",
            i.missing_prerequisite_drop_ids.join(",")
        ));
    } else if i.has_preconditions_met == Some(&Value::Bool(false)) {
        reasons.push("preconditions_not_met".into());
    }
    if i.subscription_required {
        reasons.push("subscription_required".into());
    }
    if i.progress_done && i.drop_instance_id.is_none_or(str::is_empty) {
        reasons.push("missing_drop_instance_id".into());
    }
    if i.progress_done && !i.within_claim_window {
        reasons.push("claim_window_closed".into());
    }
    dedupe(reasons)
}

pub fn map_status(status: Option<&str>, drop: Option<&Value>) -> InventoryStatus {
    let s = status.unwrap_or("").to_lowercase();
    match s.as_str() {
        "claimed" | "fulfilled" | "ended" | "complete" | "completed" => {
            return InventoryStatus::Claimed
        }
        "in_progress" | "active" | "progress" => return InventoryStatus::Progress,
        _ => {}
    }
    if drop.is_some_and(|d| is_truthy_flag(at(d, &["self", "isClaimed"]))) {
        return InventoryStatus::Claimed;
    }
    InventoryStatus::Locked
}

#[derive(Debug, Clone, PartialEq)]
pub struct DropWatchState {
    pub status: InventoryStatus,
    pub watched_minutes: f64,
    pub earned_minutes: f64,
    pub progress_done: bool,
    pub is_claimed: bool,
}

pub fn normalize_drop_watch_state(
    drop: &Value,
    raw_status: Option<&str>,
    required: f64,
    watched_minutes: f64,
    benefit_claimed: bool,
) -> DropWatchState {
    let mut watched = if watched_minutes.is_finite() {
        watched_minutes.max(0.0)
    } else {
        0.0
    };
    let mut status = map_status(raw_status, Some(drop));
    let is_claimed = is_truthy_flag(at(drop, &["self", "isClaimed"])) || benefit_claimed;
    if is_claimed {
        status = InventoryStatus::Claimed;
    }
    if status == InventoryStatus::Claimed && required > 0.0 && watched == 0.0 {
        // Claimed drops always report full progress, even on stale minute snapshots.
        watched = required;
    }
    let progress_done = required > 0.0 && watched >= required;
    if !is_claimed {
        let finished_unclaimed = progress_done && status != InventoryStatus::Claimed;
        let started_locked = watched > 0.0 && status == InventoryStatus::Locked;
        if finished_unclaimed || started_locked {
            status = InventoryStatus::Progress;
        }
    }
    let earned = if required > 0.0 {
        required.min(watched)
    } else {
        watched
    };
    DropWatchState {
        status,
        watched_minutes: watched,
        earned_minutes: earned,
        progress_done,
        is_claimed,
    }
}

fn normalize_id(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()).map(|f| {
            if f.fract() == 0.0 {
                format!("{}", f as i64)
            } else {
                f.to_string()
            }
        }),
        Value::String(s) => Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_string),
        _ => None,
    }
}

fn normalize_login(value: Option<&Value>) -> Option<String> {
    let s = value?.as_str()?.trim().to_lowercase();
    (!s.is_empty()).then_some(s)
}

fn is_allow_explicitly_disabled(allow: Option<&Value>) -> bool {
    let Some(obj) = allow.and_then(Value::as_object) else {
        return false;
    };
    // `isEnabled !== undefined`: an explicit null counts as "set" in TS too.
    match obj.get("isEnabled") {
        None => false,
        Some(v) => !is_truthy_flag(Some(v)),
    }
}

fn collect_allow_entries(allow: Option<&Value>) -> Vec<Value> {
    let Some(obj) = allow.and_then(Value::as_object) else {
        return vec![];
    };
    if is_allow_explicitly_disabled(allow) {
        return vec![];
    }
    let mut entries: Vec<Value> = Vec::new();
    if let Some(channels) = obj.get("channels").and_then(Value::as_array) {
        entries.extend(
            channels
                .iter()
                .filter(|e| !matches!(e, Value::Null | Value::Bool(false)))
                .cloned(),
        );
    }
    let direct_keys = [
        "id",
        "login",
        "name",
        "displayName",
        "broadcaster",
        "channel",
    ];
    if direct_keys.iter().any(|k| obj.contains_key(*k)) {
        let mut direct = Map::new();
        for k in direct_keys {
            if let Some(v) = obj.get(k) {
                direct.insert(k.to_string(), v.clone());
            }
        }
        entries.push(Value::Object(direct));
    }
    entries
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelFilters {
    pub ids: Vec<String>,
    pub logins: Vec<String>,
}

impl ChannelFilters {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.logins.is_empty()
    }
}

fn filters_from_entries(entries: &[Value]) -> ChannelFilters {
    let mut out = ChannelFilters::default();
    let mut ids = HashSet::new();
    let mut logins = HashSet::new();
    for entry in entries {
        if !entry.is_object() {
            continue;
        }
        let id_candidates = [
            entry.get("id"),
            at(entry, &["channel", "id"]),
            at(entry, &["broadcaster", "id"]),
        ];
        for v in id_candidates {
            if let Some(id) = normalize_id(v) {
                if ids.insert(id.clone()) {
                    out.ids.push(id);
                }
            }
        }
        for key in ["login", "name", "displayName"] {
            for v in [
                entry.get(key),
                at(entry, &["channel", key]),
                at(entry, &["broadcaster", key]),
            ] {
                if let Some(login) = normalize_login(v) {
                    if logins.insert(login.clone()) {
                        out.logins.push(login);
                    }
                }
            }
        }
    }
    out
}

/// Which channels may earn this drop. Drop-level `allow` wins over the campaign's;
/// a drop-level `allow` that is explicitly disabled means "no restriction".
pub fn allowed_channel_filters(campaign: &Value, drop: Option<&Value>) -> ChannelFilters {
    if let Some(drop) = drop {
        if is_allow_explicitly_disabled(drop.get("allow")) {
            return ChannelFilters::default();
        }
        let filters = filters_from_entries(&collect_allow_entries(drop.get("allow")));
        if !filters.is_empty() {
            return filters;
        }
    }
    filters_from_entries(&collect_allow_entries(campaign.get("allow")))
}

/// Benefit nodes of a drop. `benefitEdges` is a plain list, or a connection
/// with `edges` (each `{benefit}` or `{node}`) and/or `nodes`.
pub fn drop_benefits(drop: &Value) -> Vec<&Value> {
    let Some(raw) = drop.get("benefitEdges") else {
        return vec![];
    };
    let usable = |v: &&Value| v.is_object();
    if let Some(list) = raw.as_array() {
        return list
            .iter()
            .filter_map(|e| at(e, &["benefit"]))
            .filter(usable)
            .collect();
    }
    let mut out = Vec::new();
    for edge in arr(raw, &["edges"]) {
        if let Some(b) = at(edge, &["benefit"]).or_else(|| at(edge, &["node"])) {
            if usable(&b) {
                out.push(b);
            }
        }
    }
    for node in arr(raw, &["nodes"]) {
        if usable(&node) {
            out.push(node);
        }
    }
    out
}

pub fn drop_has_badge_or_emote(drop: &Value) -> bool {
    drop_benefits(drop).iter().any(|b| {
        let t = str_at(b, &["distributionType"])
            .unwrap_or("")
            .trim()
            .to_uppercase();
        t.contains("BADGE") || t.contains("EMOTE")
    })
}

pub fn drop_image_url(drop: &Value) -> Option<String> {
    drop_benefits(drop).iter().find_map(|b| {
        str_at(b, &["imageAssetURL"])
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    })
}

/// Benefits the user was awarded (`gameEventDrops`): id → when (`lastAwardedAt`).
pub type ClaimedBenefits = HashMap<String, Option<i64>>;

/// Whether the drop counts as claimed because of its benefits. Same rule as Twitch
/// Drops Miner: a campaign can hand out a reward that an older campaign already gave.
/// - Where Twitch says itself whether the drop is claimed (`self.isClaimed`), that wins.
/// - Otherwise the benefits count only if they were awarded while the drop ran.
///   A missing time counts, as before.
pub fn has_claimed_benefit(claimed: &ClaimedBenefits, drop: &Value) -> bool {
    if at(drop, &["self", "isClaimed"]).is_some_and(Value::is_boolean) {
        return false;
    }
    let awarded: Vec<Option<i64>> = drop_benefits(drop)
        .iter()
        .filter_map(|b| trimmed(b, &["id"]))
        .filter_map(|id| claimed.get(id).copied())
        .collect();
    let starts = parse_iso_ms(str_at(drop, &["startAt"]));
    let ends = parse_iso_ms(str_at(drop, &["endAt"]));
    !awarded.is_empty()
        && awarded.iter().all(|at| match (at, starts, ends) {
            (Some(at), Some(starts), Some(ends)) => (starts..ends).contains(at),
            _ => true,
        })
}

fn account_link_url(campaign: &Value) -> Option<String> {
    for key in ["accountLinkURL", "accountLinkUrl"] {
        let Some(t) = trimmed(campaign, &[key]) else {
            continue;
        };
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Some(t.to_string());
        }
        if lower.starts_with("www.twitch.tv/") {
            return Some(format!("https://{t}"));
        }
        if t.starts_with('/') {
            return Some(format!("https://www.twitch.tv{t}"));
        }
    }
    None
}

pub fn campaign_image_url(campaign: &Value) -> Option<String> {
    let v = trimmed(campaign, &["game", "boxArtURL"])?;
    // `String.replace` with a string pattern replaces only the first match.
    Some(
        v.replacen("{width}", "88", 1)
            .replacen("{height}", "88", 1)
            .replacen("%7Bwidth%7D", "88", 1)
            .replacen("%7Bheight%7D", "88", 1),
    )
}

fn has_preferred_merge_value(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        Value::Array(a) => !a.is_empty(),
        _ => true,
    }
}

fn record_id(v: &Value) -> Option<&str> {
    v.as_object()?
        .get("id")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn can_merge_arrays_by_id(primary: &[Value], secondary: &[Value]) -> bool {
    !primary.is_empty()
        && !secondary.is_empty()
        && primary.iter().all(|e| record_id(e).is_some())
        && secondary.iter().all(|e| record_id(e).is_some())
}

fn merge_array_by_id(primary: &[Value], secondary: &[Value], path: &mut Vec<String>) -> Vec<Value> {
    let mut by_id: HashMap<&str, &Value> = HashMap::new();
    for e in primary {
        if let Some(id) = record_id(e) {
            by_id.entry(id).or_insert(e);
        }
    }
    let mut merged = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for e in secondary {
        let Some(id) = record_id(e) else { continue };
        if !seen.insert(id) {
            continue;
        }
        path.push(id.to_string());
        if let Some(v) = merge_primary_data(by_id.get(id).copied(), Some(e), path) {
            merged.push(v);
        }
        path.pop();
    }
    for e in primary {
        let Some(id) = record_id(e) else { continue };
        if seen.contains(id) {
            continue;
        }
        merged.push(e.clone());
    }
    merged
}

/// Deep merge of two Twitch payloads for the same object. `secondary` wins where it
/// has a real value; arrays of `{id}` records merge per id; watched/required minutes
/// keep the larger number so a regressed snapshot can't lower progress.
/// `None` stands for `undefined` (a missing key); JSON `null` is a value.
pub fn merge_primary_data(
    primary: Option<&Value>,
    secondary: Option<&Value>,
    path: &mut Vec<String>,
) -> Option<Value> {
    let (p, s) = match (primary, secondary) {
        (None, s) => return s.cloned(),
        (p, None) => return p.cloned(),
        (Some(p), Some(s)) => (p, s),
    };

    if p.is_array() || s.is_array() {
        if let (Value::Array(pa), Value::Array(sa)) = (p, s) {
            if can_merge_arrays_by_id(pa, sa) {
                return Some(Value::Array(merge_array_by_id(pa, sa, path)));
            }
            return Some(if sa.is_empty() { p.clone() } else { s.clone() });
        }
        return Some(if has_preferred_merge_value(s) {
            s.clone()
        } else {
            p.clone()
        });
    }

    if let (Value::Object(po), Value::Object(so)) = (p, s) {
        let mut out = Map::new();
        let keys: Vec<&String> = po
            .keys()
            .chain(so.keys().filter(|k| !po.contains_key(*k)))
            .collect();
        for key in keys {
            path.push(key.clone());
            if let Some(v) = merge_primary_data(po.get(key), so.get(key), path) {
                out.insert(key.clone(), v);
            }
            path.pop();
        }
        return Some(Value::Object(out));
    }

    if let Some(leaf) = path.last() {
        if leaf == "currentMinutesWatched" || leaf == "requiredMinutesWatched" {
            if let (Some(a), Some(b)) = (js_number(Some(p)), js_number(Some(s))) {
                return Some(num_to_value(a.max(b)));
            }
        }
    }
    Some(if has_preferred_merge_value(s) {
        s.clone()
    } else {
        p.clone()
    })
}

pub fn is_persisted_query_not_found(message: &str) -> bool {
    message.to_lowercase().contains("persistedquerynotfound")
}

/// Raw status of a drop as the TS code read it: `self.status ?? self.state ?? status`.
pub fn drop_raw_status(drop: &Value, include_drop_state: bool) -> Option<&str> {
    str_at(drop, &["self", "status"])
        .or_else(|| str_at(drop, &["self", "state"]))
        .or_else(|| str_at(drop, &["status"]))
        .or_else(|| {
            include_drop_state
                .then(|| str_at(drop, &["state"]))
                .flatten()
        })
}

pub fn build_campaign_summaries(
    nodes: &[Value],
    claimed_benefit_ids: &ClaimedBenefits,
    now: i64,
) -> Vec<CampaignInfo> {
    let mut out = Vec::new();
    for node in nodes {
        let (Some(id), Some(name)) = (
            str_at(node, &["id"]).filter(|s| !s.is_empty()),
            str_at(node, &["name"]).filter(|s| !s.is_empty()),
        ) else {
            continue;
        };
        let game = campaign_game_name(node.get("game"));
        if game.is_empty() {
            continue;
        }
        let starts_at = str_at(node, &["startAt"]);
        let ends_at = str_at(node, &["endAt"]);
        let is_account_connected =
            at(node, &["self", "isAccountConnected"]).and_then(Value::as_bool);

        let (drops, has_unclaimed) = match node.get("timeBasedDrops").and_then(Value::as_array) {
            Some(list) => {
                let mut drops = Vec::new();
                for drop in list {
                    let Some(drop_id) = str_at(drop, &["id"]).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let required = pick_required_minutes(drop);
                    let benefit_claimed = has_claimed_benefit(claimed_benefit_ids, drop);
                    let state = normalize_drop_watch_state(
                        drop,
                        drop_raw_status(drop, true),
                        required,
                        js_number(at(drop, &["self", "currentMinutesWatched"])).unwrap_or(0.0),
                        benefit_claimed,
                    );
                    drops.push(CampaignDropInfo {
                        id: drop_id.to_string(),
                        name: str_at(drop, &["name"]).map(str::to_string),
                        required_minutes: required,
                        earned_minutes: state.earned_minutes,
                        status: state.status,
                        image_url: drop_image_url(drop),
                    });
                }
                let unclaimed = drops
                    .iter()
                    .any(|d| d.required_minutes > 0.0 && d.status != InventoryStatus::Claimed);
                (Some(drops), unclaimed)
            }
            None => (None, false),
        };

        out.push(CampaignInfo {
            id: id.to_string(),
            name: name.to_string(),
            game,
            image_url: campaign_image_url(node),
            account_link_url: account_link_url(node),
            drops,
            is_account_connected,
            starts_at: starts_at.map(str::to_string),
            ends_at: ends_at.map(str::to_string),
            status: str_at(node, &["status"]).map(str::to_string),
            is_active: is_campaign_active(starts_at, ends_at, now),
            has_unclaimed_drops: has_unclaimed,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(p: Value, s: Value) -> Value {
        merge_primary_data(Some(&p), Some(&s), &mut Vec::new()).unwrap()
    }

    // --- mergePrimaryData ---

    #[test]
    fn merge_keeps_inventory_progress_when_secondary_reports_zero() {
        let m = merge(
            json!({"timeBasedDrops": [{"id": "drop-1", "self": {"currentMinutesWatched": 17, "status": "IN_PROGRESS"}}]}),
            json!({"timeBasedDrops": [{"id": "drop-1", "requiredMinutesWatched": 60, "self": {"currentMinutesWatched": 0, "status": "LOCKED"}}]}),
        );
        let d = &m["timeBasedDrops"][0];
        assert_eq!(d["id"], "drop-1");
        assert_eq!(d["requiredMinutesWatched"], 60);
        assert_eq!(d["self"]["currentMinutesWatched"], 17);
        assert_eq!(d["self"]["status"], "LOCKED");
    }

    #[test]
    fn merge_keeps_required_minutes_when_secondary_regresses() {
        let m = merge(
            json!({"timeBasedDrops": [{"id": "drop-1", "requiredMinutesWatched": 240, "self": {"currentMinutesWatched": 240, "status": "CLAIMED"}}]}),
            json!({"timeBasedDrops": [{"id": "drop-1", "requiredMinutesWatched": 0, "self": {"currentMinutesWatched": 240, "status": "CLAIMED"}}]}),
        );
        assert_eq!(m["timeBasedDrops"][0]["requiredMinutesWatched"], 240);
    }

    #[test]
    fn merge_keeps_primary_drops_missing_from_secondary() {
        let m = merge(
            json!({"timeBasedDrops": [
                {"id": "drop-1", "self": {"currentMinutesWatched": 3}},
                {"id": "drop-2", "self": {"currentMinutesWatched": 9}}
            ]}),
            json!({"timeBasedDrops": [{"id": "drop-1", "self": {"currentMinutesWatched": 0}}]}),
        );
        let drops = m["timeBasedDrops"].as_array().unwrap();
        assert_eq!(drops.len(), 2);
        assert_eq!(drops[0]["id"], "drop-1");
        assert_eq!(drops[0]["self"]["currentMinutesWatched"], 3);
        assert_eq!(drops[1]["id"], "drop-2");
        assert_eq!(drops[1]["self"]["currentMinutesWatched"], 9);
    }

    #[test]
    fn merge_prefers_secondary_for_non_id_arrays() {
        let m = merge(
            json!({"preconditionDrops": ["a", "b"]}),
            json!({"preconditionDrops": ["c"]}),
        );
        assert_eq!(m["preconditionDrops"], json!(["c"]));
    }

    // --- extractAllowedChannelFilters ---

    #[test]
    fn filters_from_campaign_allow_channels() {
        let r = allowed_channel_filters(
            &json!({"id": "camp-1", "name": "Campaign", "allow": {"isEnabled": true, "channels": [
                {"id": "123", "login": "FooBar"},
                {"broadcaster": {"id": 456, "login": "Baz"}},
                {"channel": {"id": "123", "displayName": "StreamerName"}}
            ]}}),
            None,
        );
        assert_eq!(r.ids, vec!["123", "456"]);
        assert_eq!(r.logins, vec!["foobar", "baz", "streamername"]);
    }

    #[test]
    fn filters_empty_without_allow() {
        let r = allowed_channel_filters(&json!({"id": "camp-2", "name": "C"}), None);
        assert!(r.is_empty());
    }

    #[test]
    fn filters_prefer_drop_level_allow() {
        let campaign = json!({"id": "c", "name": "C", "allow": {"isEnabled": true, "channels": [{"id": "111", "login": "campaignonly"}]}});
        let drop = json!({"id": "d", "name": "D", "allow": {"channels": [{"channel": {"id": "222", "login": "dropspecific"}}]}});
        let r = allowed_channel_filters(&campaign, Some(&drop));
        assert_eq!(r.ids, vec!["222"]);
        assert_eq!(r.logins, vec!["dropspecific"]);
    }

    #[test]
    fn filters_support_direct_channel_shape() {
        let drop = json!({"id": "d", "name": "D", "allow": {"channel": {"id": "333", "login": "singlechannel"}}});
        let r = allowed_channel_filters(&json!({"id": "c", "name": "C"}), Some(&drop));
        assert_eq!(r.ids, vec!["333"]);
        assert_eq!(r.logins, vec!["singlechannel"]);
    }

    #[test]
    fn filters_ignore_disabled_campaign_allow() {
        let r = allowed_channel_filters(
            &json!({"id": "c", "name": "C", "allow": {"isEnabled": false, "channels": [{"id": "999", "login": "x"}]}}),
            None,
        );
        assert!(r.is_empty());
    }

    #[test]
    fn disabled_drop_allow_means_unrestricted_without_campaign_fallback() {
        let campaign = json!({"id": "c", "name": "C", "allow": {"isEnabled": true, "channels": [{"id": "111", "login": "campaignonly"}]}});
        let drop = json!({"id": "d", "name": "D", "allow": {"isEnabled": false, "channels": [{"id": "222", "login": "x"}]}});
        assert!(allowed_channel_filters(&campaign, Some(&drop)).is_empty());
    }

    // --- normalizeDropWatchState ---

    #[test]
    fn claimed_benefit_fills_minutes() {
        let drop = json!({"id": "drop-1", "name": "Drop 1", "requiredMinutesWatched": 240, "self": {"status": "LOCKED", "currentMinutesWatched": 0}});
        let n = normalize_drop_watch_state(&drop, Some("LOCKED"), 240.0, 0.0, true);
        assert!(n.is_claimed);
        assert_eq!(n.status, InventoryStatus::Claimed);
        assert_eq!(n.watched_minutes, 240.0);
        assert_eq!(n.earned_minutes, 240.0);
    }

    #[test]
    fn partial_minutes_mean_progress() {
        let drop = json!({"id": "drop-2", "name": "Drop 2", "requiredMinutesWatched": 120, "self": {"status": "LOCKED", "currentMinutesWatched": 12}});
        let n = normalize_drop_watch_state(&drop, Some("LOCKED"), 120.0, 12.0, false);
        assert!(!n.is_claimed);
        assert_eq!(n.status, InventoryStatus::Progress);
        assert_eq!(n.watched_minutes, 12.0);
        assert_eq!(n.earned_minutes, 12.0);
    }

    // --- getCampaignGameName ---

    #[test]
    fn game_name_rules() {
        assert_eq!(
            campaign_game_name(Some(
                &json!({"displayName": " Overwatch ", "name": "overwatch"})
            )),
            "Overwatch"
        );
        assert_eq!(
            campaign_game_name(Some(&json!({"name": "ARC Raiders", "slug": "arc-raiders"}))),
            "ARC Raiders"
        );
        assert_eq!(campaign_game_name(None), "");
        assert_eq!(
            campaign_game_name(Some(&json!({"displayName": "  ", "name": ""}))),
            ""
        );
    }

    // --- buildCampaignSummaries ---

    fn summaries(nodes: Value, claimed: &[&str]) -> Vec<CampaignInfo> {
        let set: ClaimedBenefits = claimed.iter().map(|s| (s.to_string(), None)).collect();
        build_campaign_summaries(nodes.as_array().unwrap(), &set, 0)
    }

    #[test]
    fn a_reward_from_an_older_campaign_does_not_claim_the_drop() {
        let at = |iso: &str| parse_iso_ms(Some(iso));
        let drop = json!({
            "startAt": "2026-12-17T10:00:00Z", "endAt": "2027-01-01T10:00:00Z",
            "benefitEdges": [{"benefit": {"id": "kit"}}],
        });
        let claimed = |when: Option<i64>| -> ClaimedBenefits { [("kit".to_string(), when)].into() };
        // awarded in an earlier campaign: the drop is still open
        assert!(!has_claimed_benefit(
            &claimed(at("2026-08-01T12:00:00Z")),
            &drop
        ));
        // awarded while this drop ran, or at an unknown time
        assert!(has_claimed_benefit(
            &claimed(at("2026-12-18T12:00:00Z")),
            &drop
        ));
        assert!(has_claimed_benefit(&claimed(None), &drop));
        // Twitch's own answer for this drop wins over the benefits
        let mut with_self = drop.clone();
        with_self["self"] = json!({"isClaimed": false, "currentMinutesWatched": 75});
        assert!(!has_claimed_benefit(
            &claimed(at("2026-12-18T12:00:00Z")),
            &with_self
        ));
        assert!(!has_claimed_benefit(&ClaimedBenefits::new(), &drop));
    }

    #[test]
    fn summary_uses_game_name_fallback() {
        let c = summaries(
            json!([{"id": "c", "name": "C", "game": {"name": "ARC Raiders"}}]),
            &[],
        );
        assert_eq!(c[0].game, "ARC Raiders");
    }

    #[test]
    fn summary_account_link_urls() {
        let c = summaries(
            json!([
                {"id": "c1", "name": "C", "game": {"displayName": "G"}, "accountLinkURL": "https://www.twitch.tv/settings/connections"},
                {"id": "c2", "name": "C", "game": {"displayName": "G"}, "accountLinkUrl": "/settings/connections"}
            ]),
            &[],
        );
        assert_eq!(
            c[0].account_link_url.as_deref(),
            Some("https://www.twitch.tv/settings/connections")
        );
        assert_eq!(
            c[1].account_link_url.as_deref(),
            Some("https://www.twitch.tv/settings/connections")
        );
    }

    #[test]
    fn summary_applies_claimed_benefits_over_stale_locked() {
        let c = summaries(
            json!([{"id": "c", "name": "C", "game": {"displayName": "G"}, "timeBasedDrops": [{
                "id": "drop-claimed", "name": "Claimed Drop", "requiredMinutesWatched": 240,
                "self": {"status": "LOCKED", "currentMinutesWatched": 0},
                "benefitEdges": [{"benefit": {"id": "benefit-1"}}]
            }]}]),
            &["benefit-1"],
        );
        let d = &c[0].drops.as_ref().unwrap()[0];
        assert_eq!(d.status, InventoryStatus::Claimed);
        assert_eq!(d.earned_minutes, 240.0);
        assert_eq!(d.required_minutes, 240.0);
    }

    #[test]
    fn summary_zero_minute_locked_drops_are_not_unclaimed() {
        let c = summaries(
            json!([{"id": "c", "name": "C", "game": {"displayName": "G"}, "timeBasedDrops": [
                {"id": "a", "name": "A", "requiredMinutesWatched": 240, "self": {"status": "CLAIMED", "currentMinutesWatched": 240, "isClaimed": true}},
                {"id": "b", "name": "B", "requiredMinutesWatched": 0, "self": {"status": "LOCKED", "currentMinutesWatched": 0}}
            ]}]),
            &[],
        );
        assert!(!c[0].has_unclaimed_drops);
    }

    #[test]
    fn summary_serializes_like_the_ts_shape() {
        let c = summaries(
            json!([{"id": "c", "name": "C", "game": {"displayName": "G", "boxArtURL": "https://x/{width}x{height}.jpg"}}]),
            &[],
        );
        let v = serde_json::to_value(&c[0]).unwrap();
        assert_eq!(v["imageUrl"], "https://x/88x88.jpg");
        assert_eq!(v["isActive"], true);
        assert_eq!(v["hasUnclaimedDrops"], false);
        assert!(v.get("drops").is_none());
    }

    // --- needsCampaignDetails ---

    #[test]
    fn details_only_for_dashboard_campaigns_without_drops() {
        assert!(needs_campaign_details(Some(
            &json!({"id": "c1", "status": "ACTIVE"})
        )));
        assert!(needs_campaign_details(Some(
            &json!({"id": "c2", "status": "UPCOMING"})
        )));
        assert!(!needs_campaign_details(Some(
            &json!({"id": "c3", "timeBasedDrops": []})
        )));
        assert!(!needs_campaign_details(Some(
            &json!({"id": "c1", "status": "expired"})
        )));
        assert!(!needs_campaign_details(Some(
            &json!({"id": "", "status": "ACTIVE"})
        )));
        assert!(!needs_campaign_details(None));
    }

    #[test]
    fn details_queries_use_numeric_user_id() {
        let q = campaign_details_queries(&["c1".into(), "c2".into()], "123456");
        assert_eq!(q.len(), 2);
        assert_eq!(
            q[0],
            json!({
                "operationName": "DropCampaignDetails",
                "extensions": {"persistedQuery": {"version": 1, "sha256Hash": DROP_CAMPAIGN_DETAILS_HASH}},
                "variables": {"channelLogin": "123456", "dropID": "c1"}
            })
        );
        assert_eq!(
            q[1]["variables"],
            json!({"channelLogin": "123456", "dropID": "c2"})
        );
    }

    // --- mergeCampaignDetails ---

    fn details_for(node: Value) -> Value {
        json!({"data": {"user": {"dropCampaign": node}}})
    }

    #[test]
    fn details_merge_into_known_campaigns() {
        let mut map = HashMap::new();
        map.insert(
            "c1".to_string(),
            json!({"id": "c1", "name": "C1", "status": "ACTIVE", "game": {"displayName": "Game"}}),
        );
        let n = merge_campaign_details(
            &mut map,
            &json!([details_for(
                json!({"id": "c1", "name": "C1", "timeBasedDrops": [{"id": "d1", "name": "Drop", "requiredMinutesWatched": 60}]})
            )]),
        );
        assert_eq!(n, 1);
        let c = &map["c1"];
        assert_eq!(c["status"], "ACTIVE");
        assert_eq!(c["game"]["displayName"], "Game");
        assert_eq!(c["timeBasedDrops"][0]["id"], "d1");
    }

    #[test]
    fn details_ignore_null_users_and_unknown_campaigns() {
        let mut map = HashMap::new();
        map.insert("c1".to_string(), json!({"id": "c1", "name": "C1"}));
        let n = merge_campaign_details(
            &mut map,
            &json!([{"data": {"user": null}}, details_for(json!({"id": "other", "name": "O", "timeBasedDrops": []}))]),
        );
        assert_eq!(n, 0);
        assert!(map["c1"].get("timeBasedDrops").is_none());
        assert!(!map.contains_key("other"));
    }

    #[test]
    fn details_accept_single_response() {
        let mut map = HashMap::new();
        map.insert("c1".to_string(), json!({"id": "c1", "name": "C1"}));
        assert_eq!(
            merge_campaign_details(&mut map, &details_for(json!({"id": "c1", "name": "C1"}))),
            1
        );
        assert_eq!(merge_campaign_details(&mut map, &Value::Null), 0);
    }

    // --- isUnmetSubscriptionDrop ---

    #[test]
    fn sub_drops_until_requirement_met() {
        assert!(is_unmet_subscription_drop(
            &json!({"id": "d", "requiredMinutesWatched": 0, "requiredSubs": 2})
        ));
        assert!(!is_unmet_subscription_drop(
            &json!({"id": "d", "requiredSubs": 2, "self": {"currentSubs": 2}})
        ));
        assert!(!is_unmet_subscription_drop(
            &json!({"id": "d", "requiredMinutesWatched": 60})
        ));
        assert!(!is_unmet_subscription_drop(
            &json!({"id": "d", "requiredMinutesWatched": 60, "requiredSubs": 0})
        ));
    }

    // --- collectBlockingReasonHints ---

    fn base() -> BlockingInput<'static> {
        BlockingInput {
            linked: true,
            within_claim_window: true,
            ..Default::default()
        }
    }

    #[test]
    fn blocking_subscription_required() {
        assert_eq!(
            blocking_reason_hints(&BlockingInput {
                subscription_required: true,
                ..base()
            }),
            vec!["subscription_required"]
        );
        assert!(blocking_reason_hints(&base()).is_empty());
    }

    #[test]
    fn blocking_nothing_for_claimed() {
        assert!(blocking_reason_hints(&BlockingInput {
            subscription_required: true,
            is_claimed: true,
            ..base()
        })
        .is_empty());
    }

    #[test]
    fn blocking_finished_drop_inside_claim_window_is_fine() {
        let r = blocking_reason_hints(&BlockingInput {
            campaign_expired: true,
            progress_done: true,
            drop_instance_id: Some("inst-1"),
            ..base()
        });
        assert!(r.is_empty());
    }

    #[test]
    fn blocking_after_claim_window() {
        let r = blocking_reason_hints(&BlockingInput {
            campaign_expired: true,
            progress_done: true,
            drop_instance_id: Some("inst-1"),
            within_claim_window: false,
            ..base()
        });
        assert_eq!(r, vec!["claim_window_closed"]);
    }

    #[test]
    fn blocking_unfinished_drop_of_expired_campaign() {
        assert_eq!(
            blocking_reason_hints(&BlockingInput {
                campaign_expired: true,
                ..base()
            }),
            vec!["campaign_expired"]
        );
    }

    #[test]
    fn blocking_preconditions_need_explicit_false() {
        let f = Value::Bool(false);
        assert_eq!(
            blocking_reason_hints(&BlockingInput {
                has_preconditions_met: Some(&f),
                ..base()
            }),
            vec!["preconditions_not_met"]
        );
        let missing = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            blocking_reason_hints(&BlockingInput {
                has_preconditions_met: Some(&f),
                missing_prerequisite_drop_ids: &missing,
                ..base()
            }),
            vec!["missing_prerequisite_drops:a,b"]
        );
    }

    #[test]
    fn benefits_from_connection_shapes() {
        let drop = json!({"benefitEdges": {
            "edges": [{"node": {"id": "a", "distributionType": "BADGE"}}, null, {"benefit": {"id": "b", "imageAssetURL": "https://img"}}],
            "nodes": [{"id": "c"}]
        }});
        let ids: Vec<&str> = drop_benefits(&drop)
            .iter()
            .filter_map(|b| str_at(b, &["id"]))
            .collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        assert!(drop_has_badge_or_emote(&drop));
        assert_eq!(drop_image_url(&drop).as_deref(), Some("https://img"));
    }

    #[test]
    fn preconditions_accept_strings_and_objects() {
        let drop = json!({"preconditionDrops": ["a", {"id": " b "}, "a", {"x": 1}, ""]});
        assert_eq!(precondition_drop_ids(&drop), vec!["a", "b"]);
    }
}
