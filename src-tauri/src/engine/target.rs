//! Port of `computeTargetDrops` (`hooks/inventory/useTargetDrops.ts`): the target
//! game's drops, campaign totals, the active drop with its live progress and
//! ETA, and whether the target is watchable at all.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::Serialize;

use super::channels::{can_progress_on_watching, is_drop_expired, remaining_minutes};
use super::rules::{
    can_earn_drop, earned_minutes, has_hard_watching_blockers, is_upcoming_drop_startable,
    required_minutes, same_game_name, Category,
};
use super::stall::ActiveDropInfo;
use super::{Watching, WithCategory};
use crate::twitch::js::parse_iso_ms;
use crate::twitch::service::InventoryItem;
use crate::twitch::utils::InventoryStatus;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetDrops {
    pub target_drops: Vec<InventoryItem>,
    pub total_drops: usize,
    pub claimed_drops: usize,
    pub total_required_minutes: f64,
    pub total_earned_minutes: f64,
    pub target_progress: f64,
    pub live_delta_applied: f64,
    pub active_drop_eta: Option<i64>,
    pub active_drop_info: Option<ActiveDropInfo>,
    pub can_watch_target: bool,
    pub show_no_drops_hint: bool,
}

pub struct TargetDropsInput<'a> {
    pub target_game: &'a str,
    pub inventory_items: &'a [InventoryItem],
    pub with_categories: &'a [WithCategory],
    pub allow_watching: bool,
    pub allow_unlinked_games: bool,
    pub watching: Option<&'a Watching>,
    pub inventory_fetched_at: Option<i64>,
    pub progress_anchor_by_drop_id: Option<&'a BTreeMap<String, i64>>,
    /// Start of the current watch session; the live anchor never predates it.
    pub watch_started_at: Option<i64>,
    /// The previous active drop: kept while still a valid candidate (anti-flicker).
    pub sticky_active_drop_id: Option<&'a str>,
    pub now: i64,
}

/// `localeCompare`-ish: case-insensitive first, then exact.
fn text_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

fn f64_cmp(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// Least remaining minutes, then soonest (future) end, then earliest start, then title.
fn candidate_cmp(a: &InventoryItem, b: &InventoryItem, now: i64) -> Ordering {
    let end = |i: &InventoryItem| {
        parse_iso_ms(i.ends_at.as_deref())
            .filter(|&e| e != 0 && e > now)
            .unwrap_or(i64::MAX)
    };
    let start = |i: &InventoryItem| parse_iso_ms(i.starts_at.as_deref()).unwrap_or(0);
    f64_cmp(remaining_minutes(a), remaining_minutes(b))
        .then_with(|| end(a).cmp(&end(b)))
        .then_with(|| start(a).cmp(&start(b)))
        .then_with(|| text_cmp(&a.title, &b.title))
}

fn campaign_label(i: &InventoryItem) -> String {
    let pick = |s: Option<&String>| s.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    pick(i.campaign_name.as_ref())
        .or_else(|| pick(i.campaign_id.as_ref()))
        .unwrap_or_else(|| format!("drop-{}", i.id))
}

fn campaign_and_drop_cmp(a: &InventoryItem, b: &InventoryItem) -> Ordering {
    text_cmp(&campaign_label(a), &campaign_label(b))
        .then_with(|| f64_cmp(required_minutes(a), required_minutes(b)))
        .then_with(|| f64_cmp(earned_minutes(a), earned_minutes(b)))
        .then_with(|| text_cmp(&a.title, &b.title))
}

fn sort_candidates(mut list: Vec<&WithCategory>, now: i64) -> Vec<&WithCategory> {
    list.sort_by(|a, b| candidate_cmp(&a.item, &b.item, now));
    list
}

/// The sticky drop while it is still in the list, else the first one.
fn prefer_sticky<'a>(list: &[&'a WithCategory], sticky: Option<&str>) -> Option<&'a WithCategory> {
    sticky
        .and_then(|id| list.iter().find(|e| e.item.id == id).copied())
        .or_else(|| list.first().copied())
}

#[derive(Default)]
struct CampaignMinutes {
    has_open: bool,
    open_req: f64,
    open_earned: f64,
    claimed_req: f64,
    claimed_earned: f64,
}

pub fn compute_target_drops<'a>(i: &TargetDropsInput<'a>) -> TargetDrops {
    let target = i.target_game;
    if target.is_empty() {
        return TargetDrops::default();
    }
    let now = i.now;
    let of_target = |e: &&WithCategory| same_game_name(&e.item.game, target);
    let sorted = |list| sort_candidates(list, now);

    let active_relevant = sorted(
        i.with_categories
            .iter()
            .filter(of_target)
            .filter(|e| can_earn_drop(&e.item, Some(e.category), i.allow_unlinked_games))
            .collect(),
    );
    let in_progress = sorted(
        i.with_categories
            .iter()
            .filter(of_target)
            .filter(|e| {
                e.category == Category::InProgress
                    && !is_drop_expired(&e.item, now)
                    && can_earn_drop(&e.item, Some(Category::InProgress), false)
            })
            .collect(),
    );
    let upcoming = sorted(
        i.with_categories
            .iter()
            .filter(of_target)
            .filter(|e| {
                e.category == Category::Upcoming
                    && can_earn_drop(&e.item, Some(Category::Upcoming), true)
            })
            .collect(),
    );

    // Target drops: actionable ones first, then the rest of the game (not expired),
    // each group sorted by campaign and drop.
    let mut active_items: Vec<&InventoryItem> = active_relevant.iter().map(|e| &e.item).collect();
    active_items.sort_by(|a, b| campaign_and_drop_cmp(a, b));
    let mut rest: Vec<&InventoryItem> = i
        .inventory_items
        .iter()
        .filter(|it| same_game_name(&it.game, target) && !is_drop_expired(it, now))
        .filter(|it| !active_items.iter().any(|a| a.id == it.id))
        .collect();
    rest.sort_by(|a, b| campaign_and_drop_cmp(a, b));
    let entries: Vec<&InventoryItem> = active_items.into_iter().chain(rest).collect();

    let claimed_drops = entries
        .iter()
        .filter(|d| d.status == InventoryStatus::Claimed)
        .count();
    let has_unclaimed_target = i.with_categories.iter().filter(of_target).any(|e| {
        let d = &e.item;
        if is_drop_expired(d, now)
            || d.status == InventoryStatus::Claimed
            || required_minutes(d) <= 0.0
            || d.blocked
            || has_hard_watching_blockers(d)
        {
            return false;
        }
        match e.category {
            Category::InProgress => true,
            Category::Upcoming => is_upcoming_drop_startable(d, i.allow_unlinked_games),
            _ => false,
        }
    });
    let has_watchable_target = !in_progress.is_empty()
        || upcoming
            .iter()
            .any(|e| is_upcoming_drop_startable(&e.item, i.allow_unlinked_games));

    // Totals per campaign: claimed drops add up, open drops count once (their max).
    let mut campaigns: Vec<(String, CampaignMinutes)> = Vec::new();
    for d in &entries {
        let key = d
            .campaign_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("drop-{}", d.id));
        let req = required_minutes(d);
        let earned = req.min(earned_minutes(d));
        let idx = match campaigns.iter().position(|(k, _)| *k == key) {
            Some(idx) => idx,
            None => {
                campaigns.push((key, CampaignMinutes::default()));
                campaigns.len() - 1
            }
        };
        let c = &mut campaigns[idx].1;
        if d.status == InventoryStatus::Claimed {
            c.claimed_req += req;
            c.claimed_earned += earned;
        } else {
            c.has_open = true;
            c.open_req = c.open_req.max(req);
            c.open_earned = c.open_earned.max(earned);
        }
    }
    let open = |c: &CampaignMinutes, v: f64| if c.has_open { v } else { 0.0 };
    let total_required: f64 = campaigns
        .iter()
        .map(|(_, c)| c.claimed_req + open(c, c.open_req))
        .sum();
    let total_earned: f64 = campaigns
        .iter()
        .map(|(_, c)| c.claimed_earned + open(c, c.open_earned))
        .sum();

    let watching_target = i.watching.is_some_and(|w| same_game_name(&w.game, target));
    let sticky = i.sticky_active_drop_id;
    let farmable = |list: &[&'a WithCategory]| -> Option<&'a WithCategory> {
        if !watching_target {
            return None;
        }
        let list: Vec<&WithCategory> = list
            .iter()
            .copied()
            .filter(|e| can_progress_on_watching(&e.item, i.watching, target))
            .collect();
        prefer_sticky(&list, sticky)
    };
    let active_entry = if i.watching.is_some() {
        farmable(&in_progress).or_else(|| farmable(&upcoming))
    } else {
        prefer_sticky(&in_progress, sticky)
    };
    let can_predict =
        watching_target && active_entry.is_some_and(|e| e.category == Category::InProgress);
    let anchor_at = active_entry.filter(|_| can_predict).and_then(|e| {
        let base = i
            .progress_anchor_by_drop_id
            .and_then(|m| m.get(&e.item.id).copied())
            .or(i.inventory_fetched_at)?;
        Some(i.watch_started_at.map_or(base, |s| base.max(s)))
    });
    let live_delta_raw = match anchor_at {
        Some(at) if can_predict && at != 0 => ((now - at) as f64 / 60_000.0).max(0.0),
        _ => 0.0,
    };
    let live_delta = live_delta_raw.min((total_required - total_earned).max(0.0));
    let active = active_entry.map(|e| &e.item);
    let req = active.map_or(0.0, required_minutes);
    let earned = active.map_or(0.0, earned_minutes);
    let live_delta_applied = if active.is_some() && can_predict {
        live_delta.min((req - earned).max(0.0))
    } else {
        0.0
    };
    let target_progress = if total_required != 0.0 {
        (((total_earned + live_delta_applied) / total_required) * 100.0)
            .round()
            .min(100.0)
    } else {
        0.0
    };
    let virtual_earned = if active.is_some() {
        req.min(earned + live_delta_applied)
    } else {
        0.0
    };
    let remaining = if active.is_some() {
        (req - virtual_earned).max(0.0)
    } else {
        0.0
    };
    let eta = (can_predict && remaining > 0.0).then(|| now + (remaining * 60_000.0).round() as i64);
    let active_drop_info = active.map(|d| ActiveDropInfo {
        id: d.id.clone(),
        title: d.title.clone(),
        required_minutes: req,
        earned_minutes: earned,
        virtual_earned,
        remaining_minutes: remaining,
        eta,
        progress_anchor_at: anchor_at,
        drop_instance_id: d.drop_instance_id.clone(),
        campaign_id: d.campaign_id.clone(),
        allowed_channel_ids: d.allowed_channel_ids.clone(),
        allowed_channel_logins: d.allowed_channel_logins.clone(),
    });

    TargetDrops {
        total_drops: entries.len(),
        target_drops: entries.into_iter().cloned().collect(),
        claimed_drops,
        total_required_minutes: total_required,
        total_earned_minutes: total_earned,
        target_progress,
        live_delta_applied,
        active_drop_eta: eta,
        active_drop_info,
        can_watch_target: i.allow_watching && has_watchable_target,
        show_no_drops_hint: !has_unclaimed_target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::{merge, raw_item};
    use serde_json::{json, Value};
    use Category::*;

    fn item(over: Value) -> InventoryItem {
        let mut base = json!({"id": "drop-1", "game": "Game", "title": "Drop 1",
            "requiredMinutes": 60, "earnedMinutes": 0, "status": "locked"});
        merge(&mut base, over);
        raw_item(base)
    }

    fn iso(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    fn watching(id: &str, game: &str) -> Watching {
        Watching {
            id: id.into(),
            name: "Streamer".into(),
            game: game.into(),
            ..Default::default()
        }
    }

    fn channel_watching(id: &str, login: &str, game: &str) -> Watching {
        Watching {
            channel_id: Some(id.into()),
            login: Some(login.into()),
            ..watching(id, game)
        }
    }

    struct Case {
        items: Vec<(InventoryItem, Category)>,
        target: &'static str,
        allow_unlinked: bool,
        watching: Option<Watching>,
        fetched_at: Option<i64>,
        anchors: Option<BTreeMap<String, i64>>,
        sticky: Option<&'static str>,
        now: i64,
    }

    impl Default for Case {
        fn default() -> Self {
            Self {
                items: vec![],
                target: "Game",
                allow_unlinked: false,
                watching: None,
                fetched_at: None,
                anchors: None,
                sticky: None,
                now: 1_000_000,
            }
        }
    }

    impl Case {
        fn run(&self) -> TargetDrops {
            let inventory: Vec<InventoryItem> = self.items.iter().map(|(i, _)| i.clone()).collect();
            let wc: Vec<WithCategory> = self
                .items
                .iter()
                .map(|(item, category)| WithCategory {
                    item: item.clone(),
                    category: *category,
                })
                .collect();
            compute_target_drops(&TargetDropsInput {
                target_game: self.target,
                inventory_items: &inventory,
                with_categories: &wc,
                allow_watching: true,
                allow_unlinked_games: self.allow_unlinked,
                watching: self.watching.as_ref(),
                inventory_fetched_at: self.fetched_at,
                progress_anchor_by_drop_id: self.anchors.as_ref(),
                watch_started_at: None,
                sticky_active_drop_id: self.sticky,
                now: self.now,
            })
        }
    }

    fn active_id(r: &TargetDrops) -> Option<&str> {
        r.active_drop_info.as_ref().map(|a| a.id.as_str())
    }

    #[test]
    fn empty_without_target() {
        let r = Case {
            target: "",
            items: vec![(item(json!({})), Upcoming)],
            ..Default::default()
        }
        .run();
        assert_eq!(r.total_drops, 0);
        assert!(!r.can_watch_target && !r.show_no_drops_hint);
    }

    #[test]
    fn sticky_active_drop_prevents_flicker() {
        let mk = |id: &str, camp: &str| {
            item(json!({"id": id, "campaignId": camp, "earnedMinutes": 30, "status": "progress"}))
        };
        let mut c = Case {
            items: vec![
                (mk("drop-a", "camp-a"), InProgress),
                (mk("drop-b", "camp-b"), InProgress),
            ],
            ..Default::default()
        };
        assert_eq!(active_id(&c.run()), Some("drop-a"));
        c.sticky = Some("drop-b");
        assert_eq!(active_id(&c.run()), Some("drop-b"));
    }

    #[test]
    fn campaign_totals() {
        let r = Case {
            items: vec![
                (
                    item(
                        json!({"campaignId": "camp-1", "earnedMinutes": 10, "status": "progress"}),
                    ),
                    InProgress,
                ),
                (
                    item(
                        json!({"id": "drop-2", "campaignId": "camp-1", "requiredMinutes": 30,
                        "earnedMinutes": 20, "status": "progress"}),
                    ),
                    InProgress,
                ),
            ],
            ..Default::default()
        }
        .run();
        assert_eq!(
            (r.total_required_minutes, r.total_earned_minutes),
            (60.0, 20.0)
        );

        let r = Case {
            items: vec![
                (
                    item(
                        json!({"id": "c", "campaignId": "camp-1", "requiredMinutes": 240,
                        "earnedMinutes": 240, "status": "claimed"}),
                    ),
                    Finished,
                ),
                (
                    item(json!({"id": "o", "campaignId": "camp-1", "requiredMinutes": 240})),
                    Upcoming,
                ),
            ],
            allow_unlinked: true,
            ..Default::default()
        }
        .run();
        assert_eq!(
            (r.total_required_minutes, r.total_earned_minutes),
            (480.0, 240.0)
        );
        assert_eq!(r.target_progress, 50.0);
    }

    #[test]
    fn active_drop_has_least_remaining_minutes() {
        let now = 2_000_000;
        let r = Case {
            items: vec![
                (
                    item(
                        json!({"id": "drop-slower", "title": "Slower", "status": "progress",
                        "requiredMinutes": 120, "earnedMinutes": 30, "endsAt": iso(now + 60_000)}),
                    ),
                    InProgress,
                ),
                (
                    item(
                        json!({"id": "drop-faster", "title": "Faster", "status": "progress",
                        "requiredMinutes": 30, "earnedMinutes": 20, "endsAt": iso(now + 120_000)}),
                    ),
                    InProgress,
                ),
            ],
            now,
            ..Default::default()
        }
        .run();
        assert_eq!(active_id(&r), Some("drop-faster"));
    }

    #[test]
    fn live_delta_while_watching() {
        let now = 6_000_000;
        let r = Case {
            items: vec![(item(json!({"status": "progress"})), InProgress)],
            watching: Some(watching("1", "Game")),
            fetched_at: Some(now - 10 * 60_000),
            now,
            ..Default::default()
        }
        .run();
        assert_eq!(r.live_delta_applied, 10.0);
        assert_eq!(r.target_progress, 17.0);
        assert!(r.can_watch_target);

        let now = 7_000_000;
        let r = Case {
            items: vec![(
                item(json!({"id": "drop-anchored", "status": "progress", "earnedMinutes": 5})),
                InProgress,
            )],
            watching: Some(watching("1", "Game")),
            fetched_at: Some(now - 10 * 60_000),
            anchors: Some(BTreeMap::from([(
                "drop-anchored".to_string(),
                now - 60_000,
            )])),
            now,
            ..Default::default()
        }
        .run();
        assert_eq!(r.live_delta_applied, 1.0);
        assert_eq!(
            r.active_drop_info.unwrap().progress_anchor_at,
            Some(now - 60_000)
        );
    }

    #[test]
    fn no_drops_hint_and_upcoming_watchability() {
        let r = Case {
            items: vec![(
                item(json!({"status": "claimed", "earnedMinutes": 60})),
                Finished,
            )],
            ..Default::default()
        }
        .run();
        assert!(!r.can_watch_target && r.show_no_drops_hint);

        let r = Case {
            items: vec![(item(json!({})), Upcoming)],
            allow_unlinked: true,
            ..Default::default()
        }
        .run();
        assert!(r.can_watch_target && !r.show_no_drops_hint);

        let linked = Case {
            items: vec![(item(json!({"linked": true})), Upcoming)],
            ..Default::default()
        }
        .run();
        assert!(linked.can_watch_target && !linked.show_no_drops_hint);
        let unlinked = Case {
            items: vec![(
                item(json!({"linked": false, "blockingReasonHints": ["account_not_linked"]})),
                Upcoming,
            )],
            ..Default::default()
        }
        .run();
        assert!(!unlinked.can_watch_target && unlinked.show_no_drops_hint);
    }

    #[test]
    fn upcoming_drop_while_watching_target() {
        let now = 8_000_000;
        let case = |over: Value, allow_unlinked| Case {
            items: vec![(item(over), Upcoming)],
            allow_unlinked,
            watching: Some(watching("1", "Game")),
            fetched_at: Some(now - 5 * 60_000),
            now,
            ..Default::default()
        };
        let r = case(json!({}), false).run();
        assert_eq!(active_id(&r), Some("drop-1"));
        assert_eq!(r.live_delta_applied, 0.0);
        assert_eq!(r.active_drop_info.unwrap().eta, None);

        let r = case(
            json!({"blockingReasonHints": ["preconditions_not_met"]}),
            true,
        )
        .run();
        assert!(r.active_drop_info.is_none() && !r.can_watch_target && r.show_no_drops_hint);

        let r = case(json!({"blockingReasonHints": ["account_not_linked"]}), true).run();
        assert!(r.can_watch_target && !r.show_no_drops_hint);
        assert_eq!(active_id(&r), Some("drop-1"));

        let r = case(
            json!({"requiredMinutes": 0, "blockingReasonHints": ["account_not_linked"]}),
            true,
        )
        .run();
        assert!(r.active_drop_info.is_none() && !r.can_watch_target && r.show_no_drops_hint);
    }

    #[test]
    fn channel_restrictions_pick_the_farmable_drop() {
        let now = 9_000_000;
        let current = channel_watching("channel-current", "currentlogin", "Game");
        let r = Case {
            items: vec![
                (
                    item(json!({"id": "drop-restricted-fast", "status": "progress", "requiredMinutes": 30,
                        "earnedMinutes": 25, "allowedChannelIds": ["channel-allowed"]})),
                    InProgress,
                ),
                (
                    item(json!({"id": "drop-open", "status": "progress", "requiredMinutes": 120,
                        "earnedMinutes": 20})),
                    InProgress,
                ),
            ],
            watching: Some(current.clone()),
            fetched_at: Some(now - 60_000),
            now,
            ..Default::default()
        }
        .run();
        assert_eq!(active_id(&r), Some("drop-open"));

        let r = Case {
            items: vec![(
                item(json!({"status": "progress", "earnedMinutes": 20,
                    "allowedChannelIds": ["another-channel"], "allowedChannelLogins": ["anotherlogin"]})),
                InProgress,
            )],
            watching: Some(current.clone()),
            fetched_at: Some(now - 5 * 60_000),
            now,
            ..Default::default()
        }
        .run();
        assert!(r.active_drop_info.is_none());
        assert_eq!(r.live_delta_applied, 0.0);

        let r = Case {
            items: vec![(
                item(json!({"status": "progress", "earnedMinutes": 60, "isClaimable": true})),
                InProgress,
            )],
            watching: Some(current),
            fetched_at: Some(now - 60_000),
            now,
            ..Default::default()
        }
        .run();
        assert!(r.active_drop_info.is_none() && !r.can_watch_target && !r.show_no_drops_hint);
    }

    #[test]
    fn no_global_fallback_while_watching_another_game() {
        let r = Case {
            items: vec![
                (
                    item(json!({"id": "f", "status": "progress", "requiredMinutes": 30, "earnedMinutes": 20})),
                    InProgress,
                ),
                (
                    item(json!({"id": "s", "status": "progress", "requiredMinutes": 120, "earnedMinutes": 20})),
                    InProgress,
                ),
            ],
            watching: Some(channel_watching("channel-other", "otherlogin", "OtherGame")),
            fetched_at: Some(11_000_000 - 60_000),
            now: 11_000_000,
            ..Default::default()
        }
        .run();
        assert!(r.active_drop_info.is_none());
    }
}
