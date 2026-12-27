//! The target game's drops, the active drop with its live progress, and whether
//! the target is watchable at all.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::channels::{can_progress_on_watching, is_drop_expired, remaining_minutes};
use super::rules::{
    can_earn_drop, earned_minutes, is_upcoming_drop_startable, required_minutes, same_game_name,
    Category,
};
use super::stall::ActiveDropInfo;
use super::{Watching, WithCategory};
use crate::twitch::js::parse_iso_ms;
use crate::twitch::service::InventoryItem;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TargetDrops {
    /// The game's drops that have not expired: earnable ones first.
    pub target_drops: Vec<InventoryItem>,
    pub active_drop_info: Option<ActiveDropInfo>,
    pub can_watch_target: bool,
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

    let has_watchable_target = !in_progress.is_empty()
        || upcoming
            .iter()
            .any(|e| is_upcoming_drop_startable(&e.item, i.allow_unlinked_games));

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
    let live_minutes = match anchor_at {
        Some(at) if can_predict && at != 0 => ((now - at) as f64 / 60_000.0).max(0.0),
        _ => 0.0,
    };
    let active_drop_info = active_entry.map(|e| &e.item).map(|d| {
        let req = required_minutes(d);
        let earned = earned_minutes(d);
        // Minutes watched since the anchor count until the drop is full.
        let virtual_earned = req.min(earned + live_minutes);
        let remaining = (req - virtual_earned).max(0.0);
        let eta =
            (can_predict && remaining > 0.0).then(|| now + (remaining * 60_000.0).round() as i64);
        ActiveDropInfo {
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
        }
    });

    TargetDrops {
        target_drops: entries.into_iter().cloned().collect(),
        active_drop_info,
        can_watch_target: i.allow_watching && has_watchable_target,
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
        assert_eq!(r, TargetDrops::default());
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
    fn live_minutes_while_watching() {
        let now = 6_000_000;
        let r = Case {
            items: vec![(item(json!({"status": "progress"})), InProgress)],
            watching: Some(watching("1", "Game")),
            fetched_at: Some(now - 10 * 60_000),
            now,
            ..Default::default()
        }
        .run();
        assert!(r.can_watch_target);
        let active = r.active_drop_info.unwrap();
        assert_eq!(
            (active.virtual_earned, active.remaining_minutes),
            (10.0, 50.0)
        );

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
        let active = r.active_drop_info.unwrap();
        assert_eq!(active.virtual_earned, 6.0);
        assert_eq!(active.progress_anchor_at, Some(now - 60_000));
    }

    /// The live minutes are capped by what the active drop still needs, not by
    /// the other drops of its campaign.
    #[test]
    fn live_minutes_ignore_the_campaigns_other_drops() {
        let now = 6_000_000;
        let drop = |id: &str, earned: i64| {
            item(
                json!({"id": id, "campaignId": "camp-1", "earnedMinutes": earned,
                "status": "progress"}),
            )
        };
        let r = Case {
            // "watched" is full and waits for its claim.
            items: vec![
                (drop("watched", 60), InProgress),
                (drop("active", 10), InProgress),
            ],
            watching: Some(watching("1", "Game")),
            fetched_at: Some(now - 10 * 60_000),
            now,
            ..Default::default()
        }
        .run();
        let active = r.active_drop_info.unwrap();
        assert_eq!(active.id, "active");
        assert_eq!(
            (active.virtual_earned, active.remaining_minutes),
            (20.0, 40.0)
        );
    }

    #[test]
    fn watchability_of_claimed_and_upcoming_drops() {
        let r = Case {
            items: vec![(
                item(json!({"status": "claimed", "earnedMinutes": 60})),
                Finished,
            )],
            ..Default::default()
        }
        .run();
        assert!(!r.can_watch_target);

        let r = Case {
            items: vec![(item(json!({})), Upcoming)],
            allow_unlinked: true,
            ..Default::default()
        }
        .run();
        assert!(r.can_watch_target);

        let linked = Case {
            items: vec![(item(json!({"linked": true})), Upcoming)],
            ..Default::default()
        }
        .run();
        assert!(linked.can_watch_target);
        let unlinked = Case {
            items: vec![(
                item(json!({"linked": false, "blockingReasonHints": ["account_not_linked"]})),
                Upcoming,
            )],
            ..Default::default()
        }
        .run();
        assert!(!unlinked.can_watch_target);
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
        let active = r.active_drop_info.unwrap();
        assert_eq!(active.id, "drop-1");
        assert_eq!((active.virtual_earned, active.eta), (0.0, None));

        let r = case(
            json!({"blockingReasonHints": ["preconditions_not_met"]}),
            true,
        )
        .run();
        assert!(r.active_drop_info.is_none() && !r.can_watch_target);

        let r = case(json!({"blockingReasonHints": ["account_not_linked"]}), true).run();
        assert!(r.can_watch_target);
        assert_eq!(active_id(&r), Some("drop-1"));

        let r = case(
            json!({"requiredMinutes": 0, "blockingReasonHints": ["account_not_linked"]}),
            true,
        )
        .run();
        assert!(r.active_drop_info.is_none() && !r.can_watch_target);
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
        assert!(r.active_drop_info.is_none() && !r.can_watch_target);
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
