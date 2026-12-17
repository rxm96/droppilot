//! Ports of `domain/dropDomain.ts`, `hooks/watch/channelAllowlist.ts` and
//! `hooks/watch/channelEngine.ts`: which channels can earn a drop, and when the
//! autopilot selects, switches or clears a channel.
//!
//! `mergeChannelList` (keep old object references for React) has no Rust counterpart.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::rules::{can_earn_drop, same_game_name};
use super::{Watching, WithCategory};
use crate::twitch::js::parse_iso_ms;
use crate::twitch::service::{ChannelInfo, InventoryItem};
use crate::twitch::tracker::{DiffEvent, DiffReason};

pub const MANUAL_PRIORITY_OVERRIDE_MS: i64 = 2 * 60_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAllowlist {
    pub ids: Vec<String>,
    pub logins: Vec<String>,
}

/// Normalized channel restriction of a drop: ids trimmed, logins trimmed and
/// lowercased, both deduplicated in first-seen order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restriction {
    pub ids: Vec<String>,
    pub logins: Vec<String>,
}

/// Appends the non-empty values that are not in `list` yet, in order. Uses a set:
/// these lists reach thousands of entries.
fn extend_unique(list: &mut Vec<String>, values: impl Iterator<Item = String>) {
    let mut seen: HashSet<String> = list.iter().cloned().collect();
    list.extend(values.filter(|v| !v.is_empty() && seen.insert(v.clone())));
}

fn normalize_login(login: &str) -> String {
    login.trim().to_lowercase()
}

impl Restriction {
    pub fn new(ids: &[String], logins: &[String]) -> Self {
        let mut r = Self::default();
        extend_unique(&mut r.ids, ids.iter().map(|id| id.trim().to_string()));
        extend_unique(&mut r.logins, logins.iter().map(|l| normalize_login(l)));
        r
    }

    pub fn from_item(item: &InventoryItem) -> Self {
        Self::new(
            item.allowed_channel_ids.as_deref().unwrap_or(&[]),
            item.allowed_channel_logins.as_deref().unwrap_or(&[]),
        )
    }

    pub fn from_allowlist(list: Option<&ChannelAllowlist>) -> Self {
        list.map_or_else(Self::default, |l| Self::new(&l.ids, &l.logins))
    }

    pub fn has_constraints(&self) -> bool {
        !self.ids.is_empty() || !self.logins.is_empty()
    }

    pub fn to_allowlist(&self) -> Option<ChannelAllowlist> {
        self.has_constraints().then(|| ChannelAllowlist {
            ids: self.ids.clone(),
            logins: self.logins.clone(),
        })
    }

    pub fn merged_with(mut self, other: Restriction) -> Restriction {
        extend_unique(&mut self.ids, other.ids.into_iter());
        extend_unique(&mut self.logins, other.logins.into_iter());
        self
    }

    pub fn matches_id(&self, id: &str) -> bool {
        let id = id.trim();
        !id.is_empty() && self.ids.iter().any(|x| x == id)
    }

    pub fn matches_login(&self, login: &str) -> bool {
        let login = normalize_login(login);
        !login.is_empty() && self.logins.contains(&login)
    }

    pub fn allows(&self, id: &str, login: &str) -> bool {
        !self.has_constraints() || self.matches_id(id) || self.matches_login(login)
    }

    pub fn allows_channel(&self, channel: &ChannelInfo) -> bool {
        self.allows(&channel.id, &channel.login)
    }
}

pub fn remaining_minutes(item: &InventoryItem) -> f64 {
    (super::rules::required_minutes(item) - super::rules::earned_minutes(item)).max(0.0)
}

/// `InventoryDrop.isExpired`.
pub fn is_drop_expired(item: &InventoryItem, now: i64) -> bool {
    if item
        .campaign_status
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_uppercase()
        == "EXPIRED"
    {
        return true;
    }
    parse_iso_ms(item.ends_at.as_deref()).is_some_and(|e| e < now)
}

/// Whether the watched channel may earn this drop. Reads the raw lists instead of
/// building a `Restriction`, which would copy them.
fn item_allows(item: &InventoryItem, w: &Watching) -> bool {
    let ids = item.allowed_channel_ids.as_deref().unwrap_or(&[]);
    let logins = item.allowed_channel_logins.as_deref().unwrap_or(&[]);
    let filled = |list: &[String]| list.iter().any(|v| !v.trim().is_empty());
    if !filled(ids) && !filled(logins) {
        return true;
    }
    let id = w.channel_id.as_deref().unwrap_or(&w.id).trim();
    let login = normalize_login(w.login.as_deref().unwrap_or(&w.name));
    (!id.is_empty() && ids.iter().any(|v| v.trim() == id))
        || (!login.is_empty() && logins.iter().any(|v| normalize_login(v) == login))
}

/// `InventoryDrop.canProgressOnWatchingChannel`.
pub fn can_progress_on_watching(
    item: &InventoryItem,
    watching: Option<&Watching>,
    target_game: &str,
) -> bool {
    match watching {
        Some(w) if same_game_name(&w.game, target_game) => item_allows(item, w),
        _ => false,
    }
}

// --- channelAllowlist --------------------------------------------------------

/// The channels that can earn the target game's drops. `None` = any channel
/// (some actionable drop is unrestricted, or nothing is actionable).
pub fn build_channel_allowlist(
    target_game: &str,
    items: &[WithCategory],
    allow_upcoming: bool,
) -> Option<ChannelAllowlist> {
    let game = target_game.trim();
    if game.is_empty() {
        return None;
    }
    let mut combined = Restriction::default();
    let mut saw_actionable = false;
    let mut last: Option<&InventoryItem> = None;
    for wc in items {
        if wc.item.game != game || !can_earn_drop(&wc.item, Some(wc.category), allow_upcoming) {
            continue;
        }
        saw_actionable = true;
        // The drops of a campaign usually carry the same list.
        let same_lists = last.is_some_and(|l| {
            l.allowed_channel_ids == wc.item.allowed_channel_ids
                && l.allowed_channel_logins == wc.item.allowed_channel_logins
        });
        if same_lists {
            continue;
        }
        last = Some(&wc.item);
        let r = Restriction::from_item(&wc.item);
        if !r.has_constraints() {
            return None;
        }
        combined = combined.merged_with(r);
    }
    if saw_actionable {
        combined.to_allowlist()
    } else {
        None
    }
}

pub fn normalize_allowlist(list: Option<&ChannelAllowlist>) -> Option<Restriction> {
    Some(Restriction::from_allowlist(list)).filter(Restriction::has_constraints)
}

/// Allowed channels first (stable), the rest after.
pub fn prioritize_channels_by_allowlist(
    channels: &[ChannelInfo],
    list: Option<&ChannelAllowlist>,
) -> Vec<ChannelInfo> {
    let Some(r) = normalize_allowlist(list) else {
        return channels.to_vec();
    };
    let (mut allowed, fallback): (Vec<ChannelInfo>, Vec<ChannelInfo>) =
        channels.iter().cloned().partition(|c| r.allows_channel(c));
    allowed.extend(fallback);
    allowed
}

/// Order-independent key of an allowlist ("" for none).
pub fn allowlist_key(list: Option<&ChannelAllowlist>) -> String {
    let Some(r) = normalize_allowlist(list) else {
        return String::new();
    };
    let (mut ids, mut logins) = (r.ids, r.logins);
    ids.sort();
    logins.sort();
    format!("{}|{}", ids.join(","), logins.join(","))
}

// --- channelEngine -----------------------------------------------------------

fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    // Close to `localeCompare` for the names Twitch returns: case-insensitive first.
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

pub fn sort_channels_by_viewers(channels: &mut [ChannelInfo]) {
    channels.sort_by(|a, b| {
        b.viewers
            .cmp(&a.viewers)
            .then_with(|| compare_names(&a.display_name, &b.display_name))
    });
}

/// Applies a tracker diff to the shown channel list.
pub fn apply_live_diff(prev: &[ChannelInfo], diff: &DiffEvent) -> Vec<ChannelInfo> {
    let mut next: Vec<ChannelInfo> = prev
        .iter()
        .filter(|c| !diff.removed_ids.contains(&c.id))
        .cloned()
        .collect();
    for c in diff.updated.iter().chain(diff.added.iter()) {
        match next.iter_mut().find(|x| x.id == c.id) {
            Some(slot) => *slot = c.clone(),
            None => next.push(c.clone()),
        }
    }
    if diff.reason != DiffReason::Viewers {
        sort_channels_by_viewers(&mut next);
    }
    next
}

/// Folds a viewer-count diff into a pending one for the same game.
pub fn merge_viewer_live_diff(base: Option<&DiffEvent>, incoming: &DiffEvent) -> DiffEvent {
    let Some(base) = base.filter(|b| b.game == incoming.game) else {
        return incoming.clone();
    };
    let mut updated: Vec<ChannelInfo> = base.updated.clone();
    for c in &incoming.updated {
        match updated.iter_mut().find(|x| x.id == c.id) {
            Some(slot) => *slot = c.clone(),
            None => updated.push(c.clone()),
        }
    }
    DiffEvent {
        at: base.at.max(incoming.at),
        updated,
        ..incoming.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDiff {
    pub at: i64,
    pub added_ids: Vec<String>,
    pub removed_ids: Vec<String>,
    pub updated_ids: Vec<String>,
    pub title_changed_ids: Vec<String>,
    pub viewer_delta_by_id: BTreeMap<String, i64>,
}

pub fn build_channel_diff(
    prev: &[ChannelInfo],
    next: &[ChannelInfo],
    at: i64,
) -> Option<ChannelDiff> {
    let mut d = ChannelDiff {
        at,
        added_ids: vec![],
        removed_ids: vec![],
        updated_ids: vec![],
        title_changed_ids: vec![],
        viewer_delta_by_id: BTreeMap::new(),
    };
    for n in next {
        let Some(p) = prev.iter().find(|p| p.id == n.id) else {
            d.added_ids.push(n.id.clone());
            continue;
        };
        let mut changed = false;
        if p.viewers != n.viewers {
            d.viewer_delta_by_id
                .insert(n.id.clone(), n.viewers - p.viewers);
            changed = true;
        }
        if p.title != n.title {
            d.title_changed_ids.push(n.id.clone());
            changed = true;
        }
        if p.login != n.login
            || p.display_name != n.display_name
            || p.stream_id != n.stream_id
            || p.language != n.language
            || p.thumbnail != n.thumbnail
            || p.game != n.game
        {
            changed = true;
        }
        if changed {
            d.updated_ids.push(n.id.clone());
        }
    }
    for p in prev {
        if !next.iter().any(|n| n.id == p.id) {
            d.removed_ids.push(p.id.clone());
        }
    }
    let empty = d.added_ids.is_empty()
        && d.removed_ids.is_empty()
        && d.updated_ids.is_empty()
        && d.title_changed_ids.is_empty();
    (!empty).then_some(d)
}

pub fn is_fresh_cache(
    fetched_at: Option<i64>,
    fetched_game: &str,
    game: &str,
    now: i64,
    refresh_window_ms: i64,
) -> bool {
    fetched_at.is_some_and(|at| fetched_game == game && now - at < refresh_window_ms)
}

pub fn should_auto_select_channel(
    allow_watching: bool,
    auto_select_enabled: bool,
    can_watch_target: bool,
    channels: &[ChannelInfo],
    watching: Option<&Watching>,
    allowlist: Option<&ChannelAllowlist>,
) -> bool {
    if !allow_watching
        || !auto_select_enabled
        || !can_watch_target
        || watching.is_some()
        || channels.is_empty()
    {
        return false;
    }
    normalize_allowlist(allowlist).is_none_or(|r| channels.iter().any(|c| r.allows_channel(c)))
}

/// The channel auto-select picks: the first allowed channel in list order.
pub fn pick_auto_select_channel<'a>(
    channels: &'a [ChannelInfo],
    allowlist: Option<&ChannelAllowlist>,
) -> Option<&'a ChannelInfo> {
    match normalize_allowlist(allowlist) {
        Some(r) => channels.iter().find(|c| r.allows_channel(c)),
        None => channels.first(),
    }
}

/// After a failed (non-auth) fetch keep the last list for the same game, so a
/// transient error doesn't clear a still-live watch session.
pub fn channels_after_fetch_failure(
    prev: &[ChannelInfo],
    fetched_game: &str,
    game: &str,
) -> Vec<ChannelInfo> {
    if !prev.is_empty() && fetched_game == game {
        prev.to_vec()
    } else {
        vec![]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SwitchReason {
    Priority,
    Offline,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AutoSwitch {
    None,
    Clear,
    Switch {
        reason: SwitchReason,
        next: Box<ChannelInfo>,
    },
}

pub fn compute_auto_switch(
    allow_watching: bool,
    watching: Option<&Watching>,
    channels: &[ChannelInfo],
    auto_switch_enabled: bool,
    force_priority_switch: bool,
    can_watch_target: bool,
    allowlist: Option<&ChannelAllowlist>,
) -> AutoSwitch {
    let (true, Some(watching)) = (allow_watching, watching) else {
        return AutoSwitch::None;
    };
    let restriction = normalize_allowlist(allowlist);
    let is_allowed = |c: &ChannelInfo| restriction.as_ref().is_none_or(|r| r.allows_channel(c));
    let preferred = restriction
        .as_ref()
        .and_then(|_| channels.iter().find(|c| is_allowed(c)));
    let force = force_priority_switch && can_watch_target;

    if let Some(current) = channels.iter().find(|c| c.id == watching.id) {
        if restriction.is_some() && !is_allowed(current) && preferred.is_none() {
            return AutoSwitch::Clear;
        }
        let Some(preferred) = preferred.filter(|_| force) else {
            return AutoSwitch::None;
        };
        if is_allowed(current) || preferred.id == current.id {
            return AutoSwitch::None;
        }
        return AutoSwitch::Switch {
            reason: SwitchReason::Priority,
            next: Box::new(preferred.clone()),
        };
    }
    if channels.is_empty() || (restriction.is_some() && preferred.is_none()) {
        return AutoSwitch::Clear;
    }
    if !auto_switch_enabled && !force {
        return AutoSwitch::None;
    }
    let next = preferred.unwrap_or(&channels[0]);
    // The watched channel left the list. Within the same game that means it went
    // offline; only another game can have a higher priority.
    let other_game = !same_game_name(&watching.game, &next.game);
    AutoSwitch::Switch {
        reason: if force && other_game {
            SwitchReason::Priority
        } else {
            SwitchReason::Offline
        },
        next: Box::new(next.clone()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualWatchOverride {
    pub at: i64,
    pub game: String,
}

pub fn is_manual_priority_override_active(
    o: Option<&ManualWatchOverride>,
    target_game: &str,
    now: i64,
    window_ms: i64,
) -> bool {
    o.is_some_and(|o| same_game_name(&o.game, target_game) && now - o.at < window_ms)
}

/// A stale fetch answer must not revive tracker subscriptions while tracking is off.
pub fn should_clear_tracker_after_stale_response(should_track_channels: bool) -> bool {
    !should_track_channels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::{channel, item};
    use crate::engine::rules::Category;
    use crate::twitch::tracker::DiffSource;
    use serde_json::json;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn al(ids: &[&str], logins: &[&str]) -> ChannelAllowlist {
        ChannelAllowlist {
            ids: s(ids),
            logins: s(logins),
        }
    }

    fn ch(over: serde_json::Value) -> ChannelInfo {
        let mut base = json!({"id": "1", "login": "alpha", "displayName": "Alpha", "title": "Streaming", "viewers": 10, "game": "Game"});
        crate::engine::rules::test_support::merge(&mut base, over);
        channel(base)
    }

    fn watching(id: &str) -> Watching {
        Watching {
            id: id.into(),
            name: "Alpha".into(),
            game: "Game".into(),
            ..Default::default()
        }
    }

    // dropDomain
    #[test]
    fn restrictions() {
        assert!(Restriction::default().allows("1", "alpha"));
        let r = Restriction::new(&s(&[" 123 "]), &s(&[" Alpha "]));
        assert!(r.allows("123", "nope"));
        assert!(r.allows("999", "alpha"));
        assert!(!r.allows("999", "beta"));
        let w = Watching {
            id: "other".into(),
            channel_id: Some("chan-1".into()),
            name: "Alpha".into(),
            login: Some("alpha".into()),
            game: "Game".into(),
            ..Default::default()
        };
        let drop = |ids: &[&str], logins: &[&str]| InventoryItem {
            allowed_channel_ids: Some(s(ids).into()),
            allowed_channel_logins: Some(s(logins).into()),
            ..Default::default()
        };
        assert!(item_allows(&drop(&[" chan-1 "], &[]), &w));
        assert!(item_allows(&drop(&[], &[" ALPHA"]), &w));
        assert!(item_allows(&drop(&[" "], &[]), &w));
        assert!(!item_allows(&drop(&["chan-2"], &["beta"]), &w));
        let merged = Restriction::from_allowlist(Some(&al(&["1"], &["alpha"])))
            .merged_with(Restriction::new(&s(&["2", "1"]), &s(&["beta", "alpha"])));
        assert!(merged.matches_id("2") && merged.matches_login("beta"));
        assert_eq!(
            merged.to_allowlist(),
            Some(al(&["1", "2"], &["alpha", "beta"]))
        );
    }

    #[test]
    fn drop_minutes_and_expiry() {
        let d = item(json!({"requiredMinutes": 45, "earnedMinutes": 12}));
        assert_eq!(remaining_minutes(&d), 33.0);
        let now = parse_iso_ms(Some("2026-12-16T00:00:00Z")).unwrap();
        assert!(is_drop_expired(
            &item(json!({"campaignStatus": "EXPIRED"})),
            now
        ));
        assert!(is_drop_expired(
            &item(json!({"campaignStatus": "ACTIVE", "endsAt": "2026-12-15T23:59:59Z"})),
            now
        ));
        assert!(!is_drop_expired(
            &item(json!({"campaignStatus": "ACTIVE"})),
            now
        ));
    }

    // channelAllowlist
    fn wc(over: serde_json::Value, category: Category) -> WithCategory {
        let mut base = json!({"title": "Drop", "earnedMinutes": 0, "dropInstanceId": null, "campaignId": null});
        crate::engine::rules::test_support::merge(&mut base, over);
        WithCategory {
            item: item(base),
            category,
        }
    }

    #[test]
    fn allowlist_from_actionable_drops() {
        let items = vec![
            wc(
                json!({"id": "a", "allowedChannelIds": ["1", "2"], "allowedChannelLogins": ["alpha"]}),
                Category::InProgress,
            ),
            wc(
                json!({"id": "b", "allowedChannelIds": ["2", "3"], "allowedChannelLogins": ["Beta", "alpha"]}),
                Category::InProgress,
            ),
            wc(
                json!({"id": "c", "game": "Other", "allowedChannelIds": ["999"], "allowedChannelLogins": ["other"]}),
                Category::InProgress,
            ),
        ];
        assert_eq!(
            build_channel_allowlist("Game", &items, false),
            Some(al(&["1", "2", "3"], &["alpha", "beta"]))
        );
    }

    #[test]
    fn allowlist_ignores_non_actionable_and_unrestricted() {
        let items = vec![
            wc(
                json!({"id": "claimed", "status": "claimed", "allowedChannelIds": ["1"]}),
                Category::Finished,
            ),
            wc(
                json!({"id": "blocked", "status": "locked", "blocked": true, "allowedChannelIds": ["2"]}),
                Category::Upcoming,
            ),
            wc(json!({"id": "unrestricted"}), Category::InProgress),
        ];
        assert_eq!(build_channel_allowlist("Game", &items, false), None);
        let items = vec![
            wc(
                json!({"id": "r", "allowedChannelIds": ["1"], "allowedChannelLogins": ["alpha"]}),
                Category::InProgress,
            ),
            wc(json!({"id": "u"}), Category::InProgress),
        ];
        assert_eq!(build_channel_allowlist("Game", &items, false), None);
        let items = vec![wc(
            json!({"id": "up", "status": "locked", "allowedChannelIds": ["42"], "allowedChannelLogins": ["future"]}),
            Category::Upcoming,
        )];
        assert_eq!(build_channel_allowlist("Game", &items, false), None);
        assert_eq!(
            build_channel_allowlist("Game", &items, true),
            Some(al(&["42"], &["future"]))
        );
    }

    #[test]
    fn allowlist_helpers() {
        assert_eq!(normalize_allowlist(None), None);
        assert_eq!(normalize_allowlist(Some(&al(&[], &[]))), None);
        let channels = vec![
            ch(json!({"id": "1", "login": "alpha"})),
            ch(json!({"id": "2", "login": "beta"})),
        ];
        let ids = |v: Vec<ChannelInfo>| v.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(
            ids(prioritize_channels_by_allowlist(
                &channels,
                Some(&al(&["2"], &[]))
            )),
            vec!["2", "1"]
        );
        assert_eq!(
            ids(prioritize_channels_by_allowlist(&channels, None)),
            vec!["1", "2"]
        );
        assert_eq!(
            allowlist_key(Some(&al(&["b", "a"], &["y", "x"]))),
            allowlist_key(Some(&al(&["a", "b"], &["x", "y"])))
        );
        assert_eq!(allowlist_key(None), "");
    }

    // channelEngine
    #[test]
    fn channel_diffs() {
        let prev = vec![ch(json!({"viewers": 10, "title": "Old"}))];
        let next = vec![
            ch(json!({"viewers": 14, "title": "New"})),
            ch(json!({"id": "2", "login": "beta", "displayName": "Beta", "viewers": 5})),
        ];
        let d = build_channel_diff(&prev, &next, 1_000).unwrap();
        assert_eq!(d.added_ids, s(&["2"]));
        assert_eq!(d.updated_ids, s(&["1"]));
        assert_eq!(d.title_changed_ids, s(&["1"]));
        assert_eq!(d.viewer_delta_by_id["1"], 4);
        assert_eq!(
            build_channel_diff(&[ch(json!({}))], &[ch(json!({}))], 1),
            None
        );
    }

    #[test]
    fn live_diff_and_sorting() {
        let prev = vec![
            ch(json!({"id": "1", "viewers": 10})),
            ch(json!({"id": "2", "viewers": 5})),
        ];
        let diff = DiffEvent {
            game: "Game".into(),
            at: 1_000,
            source: DiffSource::Ws,
            reason: DiffReason::StreamUp,
            added: vec![ch(json!({"id": "3", "viewers": 15}))],
            removed_ids: vec![],
            updated: vec![],
        };
        assert_eq!(apply_live_diff(&prev, &diff)[0].id, "3");
        let mut list = vec![
            ch(json!({"id": "a", "viewers": 5})),
            ch(json!({"id": "b", "viewers": 20})),
            ch(json!({"id": "c", "viewers": 10})),
        ];
        sort_channels_by_viewers(&mut list);
        assert_eq!(
            list.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );
        let mut list = vec![
            ch(json!({"id": "1", "displayName": "Bravo"})),
            ch(json!({"id": "2", "displayName": "Alpha"})),
        ];
        sort_channels_by_viewers(&mut list);
        assert_eq!(list[0].display_name, "Alpha");
    }

    #[test]
    fn auto_select() {
        let channels = vec![ch(json!({}))];
        assert!(should_auto_select_channel(
            true, true, true, &channels, None, None
        ));
        assert!(!should_auto_select_channel(
            true,
            true,
            true,
            &channels,
            None,
            Some(&al(&["999"], &[]))
        ));
        let a = ch(json!({"id": "a", "login": "alpha", "viewers": 50}));
        let b = ch(json!({"id": "b", "login": "beta", "viewers": 20}));
        let list = vec![a.clone(), b.clone()];
        assert_eq!(pick_auto_select_channel(&list, None), Some(&a));
        assert_eq!(
            pick_auto_select_channel(&list, Some(&al(&[], &["beta"]))),
            Some(&b)
        );
        assert_eq!(pick_auto_select_channel(&[], None), None);
        assert_eq!(
            pick_auto_select_channel(&[a], Some(&al(&["zzz"], &[]))),
            None
        );
    }

    #[test]
    fn auto_switch() {
        let w = watching("1");
        let beta = ch(json!({"id": "2", "displayName": "Beta"}));
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                std::slice::from_ref(&beta),
                true,
                false,
                true,
                None
            ),
            AutoSwitch::Switch {
                reason: SwitchReason::Offline,
                next: Box::new(beta.clone())
            }
        );
        let other = ch(json!({"id": "2", "displayName": "Beta", "game": "Other"}));
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                std::slice::from_ref(&other),
                false,
                true,
                true,
                None
            ),
            AutoSwitch::Switch {
                reason: SwitchReason::Priority,
                next: Box::new(other)
            }
        );
        let two = vec![
            ch(json!({"id": "1", "login": "alpha"})),
            ch(json!({"id": "2", "login": "beta", "displayName": "Beta"})),
        ];
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                &two,
                true,
                true,
                true,
                Some(&al(&["2"], &[]))
            ),
            AutoSwitch::Switch {
                reason: SwitchReason::Priority,
                next: Box::new(two[1].clone())
            }
        );
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                &two,
                true,
                true,
                true,
                Some(&al(&["1", "2"], &[]))
            ),
            AutoSwitch::None
        );
        assert_eq!(
            compute_auto_switch(true, Some(&w), &[], true, false, true, None),
            AutoSwitch::Clear
        );
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                &[beta],
                true,
                false,
                true,
                Some(&al(&["999"], &[]))
            ),
            AutoSwitch::Clear
        );
        assert_eq!(
            compute_auto_switch(
                true,
                Some(&w),
                &two[..1],
                true,
                true,
                true,
                Some(&al(&["999"], &[]))
            ),
            AutoSwitch::Clear
        );
        assert_eq!(
            compute_auto_switch(false, Some(&w), &two, true, true, true, None),
            AutoSwitch::None
        );
        assert_eq!(
            compute_auto_switch(true, None, &two, true, true, true, None),
            AutoSwitch::None
        );
    }

    #[test]
    fn a_forced_switch_names_the_right_reason() {
        let mut w = watching("1");
        let next = [ch(json!({"id": "2", "login": "beta", "game": "Game"}))];
        for (game, expected) in [
            ("Game", SwitchReason::Offline),
            ("Other", SwitchReason::Priority),
        ] {
            w.game = game.into();
            match compute_auto_switch(true, Some(&w), &next, true, true, true, None) {
                AutoSwitch::Switch { reason, .. } => assert_eq!(reason, expected),
                other => panic!("expected a switch, got {other:?}"),
            }
        }
    }

    #[test]
    fn misc_helpers() {
        assert!(is_fresh_cache(Some(1_000), "Game", "Game", 1_500, 1_000));
        assert!(!is_fresh_cache(None, "Game", "Game", 1_500, 1_000));
        let o = |g: &str| ManualWatchOverride {
            at: 1_000,
            game: g.into(),
        };
        assert!(is_manual_priority_override_active(
            Some(&o("Game")),
            "Game",
            1_500,
            1_000
        ));
        assert!(!is_manual_priority_override_active(
            Some(&o("Other")),
            "Game",
            1_500,
            1_000
        ));
        assert!(!is_manual_priority_override_active(
            Some(&o("Game")),
            "Game",
            3_000,
            1_000
        ));
        assert!(should_clear_tracker_after_stale_response(false));
        assert!(!should_clear_tracker_after_stale_response(true));
        let live = vec![
            ch(json!({"id": "1"})),
            ch(json!({"id": "2", "login": "beta"})),
        ];
        let kept = channels_after_fetch_failure(&live, "Game", "Game");
        assert_eq!(kept, live);
        assert_eq!(
            compute_auto_switch(true, Some(&watching("1")), &kept, true, false, true, None),
            AutoSwitch::None
        );
        assert!(channels_after_fetch_failure(&live, "Other", "Game").is_empty());
    }
}
