//! Port of `domain/farmPlan.ts`: predicts when each drop will be ready, in the
//! order the watch engine will farm them (the overview's "plan · today" table).
//!
//! Inside one game Twitch credits every time-based drop at once, so each drop is
//! ready `required − earned` minutes after the game starts (the active drop uses
//! its live ETA). A chained drop starts when its last prerequisite is ready. The
//! next game starts when the previous game's last drop is ready. It is an
//! estimate that assumes continuous watching.

use std::collections::HashMap;

use serde::Serialize;

use super::rules::{can_earn_drop, same_game_name};
use super::WithCategory;
use crate::twitch::js::parse_iso_ms;
use crate::twitch::service::InventoryItem;
use crate::twitch::utils::InventoryStatus;

const MINUTE_MS: f64 = 60_000.0;
const PREREQ_PREFIX: &str = "missing_prerequisite_drops:";
/// Mirrors the service: every hint except these two sets `blocked`.
const SOFT_HINTS: [&str; 2] = ["missing_drop_instance_id", "account_not_linked"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FarmPlanStatus {
    Watching,
    Next,
    Queued,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FarmPlanDropRow {
    pub drop_id: String,
    pub game: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign_id: Option<String>,
    pub earned_minutes: f64,
    pub required_minutes: f64,
    /// `None` when blocked.
    pub ready_at: Option<i64>,
    pub status: FarmPlanStatus,
    /// First blocking hint, or "blocked". Only on blocked rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    /// `ready_at` is after the campaign's end.
    pub wont_finish_in_time: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FarmPlanRow {
    Drop(FarmPlanDropRow),
    Switch { game: String, at: i64 },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FarmPlan {
    pub rows: Vec<FarmPlanRow>,
    pub done_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveDropEta<'a> {
    pub id: &'a str,
    pub eta: Option<i64>,
}

pub struct FarmPlanInput<'a> {
    pub with_categories: &'a [WithCategory],
    /// The user's own ranked games in inventory spelling (not the full priority
    /// order): only these games and the active target get blocked rows.
    pub game_order: &'a [String],
    /// Output of `computeFallbackOrder`.
    pub fallback_order: &'a [String],
    pub obey_priority: bool,
    pub active_target_game: &'a str,
    pub active_drop: Option<ActiveDropEta<'a>>,
    pub allow_upcoming: bool,
    pub now: i64,
}

fn prerequisite_ids(item: &InventoryItem) -> Vec<String> {
    item.blocking_reason_hints
        .iter()
        .find_map(|h| h.strip_prefix(PREREQ_PREFIX))
        .map(|rest| {
            rest.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Fully earned or waiting to be claimed: a claim concern, not a plan row.
fn is_finished(item: &InventoryItem) -> bool {
    item.is_claimable
        || item.required_minutes <= 0.0
        || item.earned_minutes >= item.required_minutes
}

fn ends_at_ms(item: &InventoryItem) -> Option<i64> {
    parse_iso_ms(item.ends_at.as_deref())
}

fn remaining_ms(item: &InventoryItem) -> i64 {
    ((item.required_minutes - item.earned_minutes).max(0.0) * MINUTE_MS).round() as i64
}

fn push_game(list: &mut Vec<String>, game: &str) {
    if !game.trim().is_empty() && !list.iter().any(|g| same_game_name(g, game)) {
        list.push(game.to_string());
    }
}

fn game_sequence(input: &FarmPlanInput) -> (Vec<String>, Vec<String>) {
    let mut ranked = Vec::new();
    push_game(&mut ranked, input.active_target_game);
    for g in input.game_order {
        push_game(&mut ranked, g);
    }
    let mut games = Vec::new();
    for g in &ranked {
        push_game(&mut games, g);
    }
    if !input.obey_priority {
        for g in input.fallback_order {
            push_game(&mut games, g);
        }
    }
    (games, ranked)
}

fn drop_row(item: &InventoryItem, ready_at: Option<i64>) -> FarmPlanDropRow {
    let ends_at = ends_at_ms(item);
    FarmPlanDropRow {
        drop_id: item.id.clone(),
        game: item.game.clone(),
        title: item.title.clone(),
        campaign_id: item.campaign_id.clone(),
        earned_minutes: item.earned_minutes,
        required_minutes: item.required_minutes,
        ready_at,
        status: if ready_at.is_none() {
            FarmPlanStatus::Blocked
        } else {
            FarmPlanStatus::Queued
        },
        blocked_reason: None,
        wont_finish_in_time: matches!((ready_at, ends_at), (Some(r), Some(e)) if r > e),
    }
}

pub fn build_farm_plan(input: &FarmPlanInput) -> FarmPlan {
    let (games, ranked) = game_sequence(input);
    let mut rows = Vec::new();
    let mut cursor = input.now;
    let mut had_timed_game = false;
    let mut done_at = None;
    let active_id = input.active_drop.map(|a| a.id);
    let can_earn =
        |e: &WithCategory| can_earn_drop(&e.item, Some(e.category), input.allow_upcoming);

    for game in &games {
        let entries: Vec<&WithCategory> = input
            .with_categories
            .iter()
            .filter(|e| {
                same_game_name(&e.item.game, game)
                    && e.item.status != InventoryStatus::Claimed
                    && !is_finished(&e.item)
                    && !e
                        .item
                        .blocking_reason_hints
                        .iter()
                        .any(|h| h == "campaign_expired")
            })
            .collect();

        let mut ready_at: HashMap<String, i64> = HashMap::new();
        let earnable: Vec<&WithCategory> =
            entries.iter().copied().filter(|e| can_earn(e)).collect();
        // The snapshot can be up to an hour old; the active drop's live ETA already
        // includes the minutes watched since, which also count for the game's other drops.
        let active_entry = earnable
            .iter()
            .find(|e| Some(e.item.id.as_str()) == active_id);
        let live_eta = active_entry.and(input.active_drop).and_then(|a| a.eta);
        let live_delta_ms = match (active_entry, live_eta) {
            (Some(e), Some(eta)) => (cursor + remaining_ms(&e.item) - eta).max(0),
            _ => 0,
        };
        for e in &earnable {
            let is_active = active_entry.is_some_and(|a| a.item.id == e.item.id);
            let at = match live_eta {
                Some(eta) if is_active => eta,
                _ => cursor + (remaining_ms(&e.item) - live_delta_ms).max(0),
            };
            ready_at.insert(e.item.id.clone(), at);
        }

        // Chained drops unlock once their prerequisites are ready; resolve in
        // passes so chains of any depth settle. The service sets `blocked` because
        // of the prerequisite hint, so judge them without it.
        let mut pending: Vec<&WithCategory> = entries
            .iter()
            .copied()
            .filter(|e| {
                if ready_at.contains_key(&e.item.id) || prerequisite_ids(&e.item).is_empty() {
                    return false;
                }
                let rest: Vec<String> = e
                    .item
                    .blocking_reason_hints
                    .iter()
                    .filter(|h| !h.starts_with(PREREQ_PREFIX))
                    .cloned()
                    .collect();
                let unchained = WithCategory {
                    item: InventoryItem {
                        blocked: rest.iter().any(|h| !SOFT_HINTS.contains(&h.as_str())),
                        blocking_reason_hints: rest,
                        ..e.item.clone()
                    },
                    category: e.category,
                };
                can_earn(&unchained)
            })
            .collect();
        let mut progressed = true;
        while !pending.is_empty() && progressed {
            progressed = false;
            pending.retain(|e| {
                let times: Option<Vec<i64>> = prerequisite_ids(&e.item)
                    .iter()
                    .map(|id| ready_at.get(id).copied())
                    .collect();
                let Some(times) = times else { return true };
                let start = times.into_iter().max().unwrap_or(cursor);
                ready_at.insert(e.item.id.clone(), start + remaining_ms(&e.item));
                progressed = true;
                false
            });
        }

        let is_ranked = ranked.iter().any(|g| same_game_name(g, game));
        let blocked: Vec<&WithCategory> = if is_ranked {
            entries
                .iter()
                .copied()
                .filter(|e| !ready_at.contains_key(&e.item.id))
                .collect()
        } else {
            vec![]
        };
        if ready_at.is_empty() && blocked.is_empty() {
            continue;
        }

        let mut timed: Vec<(FarmPlanDropRow, Option<i64>)> = entries
            .iter()
            .filter_map(|e| {
                let at = *ready_at.get(&e.item.id)?;
                Some((drop_row(&e.item, Some(at)), ends_at_ms(&e.item)))
            })
            .collect();
        timed.sort_by_key(|(r, _)| r.ready_at);

        if !timed.is_empty() {
            if had_timed_game {
                rows.push(FarmPlanRow::Switch {
                    game: game.clone(),
                    at: cursor,
                });
            }
            had_timed_game = true;
            // A drop whose campaign ends first stops counting at its end; the
            // engine moves on then, so the game ends there.
            cursor = timed
                .iter()
                .map(|(r, end)| match (r.wont_finish_in_time, end) {
                    (true, Some(end)) => *end,
                    _ => r.ready_at.unwrap_or(cursor),
                })
                .max()
                .unwrap_or(cursor);
            done_at = Some(cursor);
        }
        rows.extend(timed.into_iter().map(|(r, _)| FarmPlanRow::Drop(r)));
        for e in blocked {
            let mut row = drop_row(&e.item, None);
            row.blocked_reason = Some(
                e.item
                    .blocking_reason_hints
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "blocked".into()),
            );
            rows.push(FarmPlanRow::Drop(row));
        }
    }

    let mut next_assigned = false;
    for row in &mut rows {
        let FarmPlanRow::Drop(row) = row else {
            continue;
        };
        if row.status == FarmPlanStatus::Blocked {
            continue;
        }
        if active_id == Some(row.drop_id.as_str()) {
            row.status = FarmPlanStatus::Watching;
        } else if !next_assigned {
            row.status = FarmPlanStatus::Next;
            next_assigned = true;
        }
    }

    FarmPlan { rows, done_at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::{merge, raw_item};
    use crate::engine::rules::Category;
    use serde_json::{json, Value};

    const MIN: i64 = 60_000;
    // 2026-11-06 14:14 local in the TS test; any fixed instant works here.
    const NOW: i64 = 1_793_974_440_000;

    fn item(id: &str, game: &str, over: Value) -> InventoryItem {
        let mut base = json!({
            "id": id, "game": game, "title": id, "status": "progress",
            "requiredMinutes": 60, "earnedMinutes": 0, "linked": true,
        });
        merge(&mut base, over);
        raw_item(base)
    }

    fn iso(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    fn categorize(items: Vec<InventoryItem>) -> Vec<WithCategory> {
        items
            .into_iter()
            .map(|item| {
                let category = match item.status {
                    InventoryStatus::Progress => Category::InProgress,
                    InventoryStatus::Locked => Category::Upcoming,
                    InventoryStatus::Claimed => Category::Finished,
                };
                WithCategory { item, category }
            })
            .collect()
    }

    struct Opts {
        game_order: Vec<String>,
        fallback_order: Vec<String>,
        obey_priority: bool,
        active_target: &'static str,
        active: Option<(&'static str, Option<i64>)>,
        now: i64,
    }

    impl Default for Opts {
        fn default() -> Self {
            Self {
                game_order: vec![],
                fallback_order: vec![],
                obey_priority: false,
                active_target: "Valorant",
                active: None,
                now: NOW,
            }
        }
    }

    fn games(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn plan(items: Vec<InventoryItem>, o: Opts) -> FarmPlan {
        let wc = categorize(items);
        build_farm_plan(&FarmPlanInput {
            with_categories: &wc,
            game_order: &o.game_order,
            fallback_order: &o.fallback_order,
            obey_priority: o.obey_priority,
            active_target_game: o.active_target,
            active_drop: o.active.map(|(id, eta)| ActiveDropEta { id, eta }),
            allow_upcoming: false,
            now: o.now,
        })
    }

    fn drops(p: &FarmPlan) -> Vec<&FarmPlanDropRow> {
        p.rows
            .iter()
            .filter_map(|r| match r {
                FarmPlanRow::Drop(d) => Some(d),
                _ => None,
            })
            .collect()
    }

    fn drop<'a>(p: &'a FarmPlan, id: &str) -> Option<&'a FarmPlanDropRow> {
        drops(p).into_iter().find(|d| d.drop_id == id)
    }

    fn ids(p: &FarmPlan) -> Vec<&str> {
        drops(p).iter().map(|d| d.drop_id.as_str()).collect()
    }

    fn switches(p: &FarmPlan) -> Vec<(&str, i64)> {
        p.rows
            .iter()
            .filter_map(|r| match r {
                FarmPlanRow::Switch { game, at } => Some((game.as_str(), *at)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn active_drop_uses_live_eta() {
        let p = plan(
            vec![item("pv", "Valorant", json!({"earnedMinutes": 40}))],
            Opts {
                active: Some(("pv", Some(NOW + 20 * MIN))),
                ..Default::default()
            },
        );
        let d = drop(&p, "pv").unwrap();
        assert_eq!(d.ready_at, Some(NOW + 20 * MIN));
        assert_eq!(d.status, FarmPlanStatus::Watching);
    }

    #[test]
    fn drops_of_one_game_progress_at_once() {
        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                item(
                    "pc",
                    "Valorant",
                    json!({"status": "locked", "requiredMinutes": 120}),
                ),
            ],
            Opts::default(),
        );
        let pv = drop(&p, "pv").unwrap();
        assert_eq!(
            (pv.ready_at, pv.status),
            (Some(NOW + 20 * MIN), FarmPlanStatus::Next)
        );
        let pc = drop(&p, "pc").unwrap();
        assert_eq!(
            (pc.ready_at, pc.status),
            (Some(NOW + 120 * MIN), FarmPlanStatus::Queued)
        );
    }

    #[test]
    fn next_game_starts_after_previous_with_switch_row() {
        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                item(
                    "pc",
                    "Valorant",
                    json!({"status": "locked", "requiredMinutes": 120}),
                ),
                item(
                    "ls",
                    "Apex Legends",
                    json!({"earnedMinutes": 90, "requiredMinutes": 120}),
                ),
            ],
            Opts {
                game_order: games(&["Valorant", "Apex Legends"]),
                ..Default::default()
            },
        );
        let idx = p
            .rows
            .iter()
            .position(|r| matches!(r, FarmPlanRow::Switch { .. }))
            .unwrap();
        assert_eq!(
            p.rows[idx],
            FarmPlanRow::Switch {
                game: "Apex Legends".into(),
                at: NOW + 120 * MIN
            }
        );
        let FarmPlanRow::Drop(next) = &p.rows[idx + 1] else {
            panic!()
        };
        assert_eq!(
            (next.drop_id.as_str(), next.ready_at),
            ("ls", Some(NOW + 150 * MIN))
        );
        assert_eq!(p.done_at, Some(NOW + 150 * MIN));
    }

    #[test]
    fn chained_drop_starts_after_prerequisite() {
        let p = plan(
            vec![
                item("a", "Valorant", json!({"status": "locked"})),
                item(
                    "b",
                    "Valorant",
                    json!({"status": "locked", "requiredMinutes": 30, "blocked": true,
                        "blockingReasonHints": ["missing_prerequisite_drops:a"]}),
                ),
            ],
            Opts::default(),
        );
        let b = drop(&p, "b").unwrap();
        assert_eq!(
            (b.ready_at, b.status),
            (Some(NOW + 90 * MIN), FarmPlanStatus::Queued)
        );
    }

    #[test]
    fn finished_claimed_and_expired_drops_are_left_out() {
        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                item(
                    "ready",
                    "Valorant",
                    json!({"earnedMinutes": 60, "isClaimable": true}),
                ),
                item("full", "Valorant", json!({"earnedMinutes": 60})),
            ],
            Opts::default(),
        );
        assert_eq!(ids(&p), ["pv"]);
        let p = plan(
            vec![
                item(
                    "done",
                    "Valorant",
                    json!({"status": "claimed", "earnedMinutes": 60}),
                ),
                item(
                    "old",
                    "Valorant",
                    json!({"status": "locked", "blockingReasonHints": ["campaign_expired"]}),
                ),
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
            ],
            Opts::default(),
        );
        assert_eq!(ids(&p), ["pv"]);
    }

    #[test]
    fn live_progress_counts_for_other_drops_of_the_game() {
        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                item("pc", "Valorant", json!({"requiredMinutes": 120})),
            ],
            Opts {
                active: Some(("pv", Some(NOW + 10 * MIN))),
                ..Default::default()
            },
        );
        assert_eq!(drop(&p, "pc").unwrap().ready_at, Some(NOW + 110 * MIN));
    }

    #[test]
    fn early_campaign_end_ends_the_game_early() {
        let p = plan(
            vec![
                item("x", "Valorant", json!({"endsAt": iso(NOW + 30 * MIN)})),
                item("y", "Apex Legends", json!({"requiredMinutes": 10})),
            ],
            Opts {
                game_order: games(&["Valorant", "Apex Legends"]),
                ..Default::default()
            },
        );
        assert_eq!(switches(&p), [("Apex Legends", NOW + 30 * MIN)]);
        assert_eq!(drop(&p, "y").unwrap().ready_at, Some(NOW + 40 * MIN));
        assert!(drop(&p, "x").unwrap().wont_finish_in_time);
    }

    #[test]
    fn blocked_rows_only_for_ranked_games() {
        let unlinked = |id: &str, game: &str, req: i64| {
            item(
                id,
                game,
                json!({"status": "locked", "linked": false, "requiredMinutes": req,
                    "blockingReasonHints": ["account_not_linked"]}),
            )
        };
        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                unlinked("icon", "Overwatch 2", 60),
            ],
            Opts {
                game_order: games(&["Valorant"]),
                fallback_order: games(&["Overwatch 2"]),
                ..Default::default()
            },
        );
        assert!(drop(&p, "icon").is_none());

        let p = plan(
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                unlinked("door", "Rust", 180),
            ],
            Opts {
                game_order: games(&["Valorant", "Rust"]),
                ..Default::default()
            },
        );
        let door = drop(&p, "door").unwrap();
        assert_eq!(door.status, FarmPlanStatus::Blocked);
        assert_eq!(door.blocked_reason.as_deref(), Some("account_not_linked"));
        assert_eq!(door.ready_at, None);
        assert!(switches(&p).is_empty());
        assert_eq!(p.done_at, Some(NOW + 20 * MIN));
    }

    #[test]
    fn strict_mode_ignores_fallback_games() {
        let items = || {
            vec![
                item("pv", "Valorant", json!({"earnedMinutes": 40})),
                item(
                    "st",
                    "Counter-Strike 2",
                    json!({"earnedMinutes": 45, "requiredMinutes": 90}),
                ),
            ]
        };
        let opts = |obey| Opts {
            game_order: games(&["Valorant"]),
            fallback_order: games(&["Counter-Strike 2"]),
            obey_priority: obey,
            ..Default::default()
        };
        assert!(drop(&plan(items(), opts(true)), "st").is_none());
        assert_eq!(ids(&plan(items(), opts(false))), ["pv", "st"]);
    }

    #[test]
    fn ready_times_follow_now_while_idle() {
        let items = || vec![item("pv", "Valorant", json!({"earnedMinutes": 40}))];
        assert_eq!(
            drop(&plan(items(), Opts::default()), "pv")
                .unwrap()
                .ready_at,
            Some(NOW + 20 * MIN)
        );
        let later = plan(
            items(),
            Opts {
                now: NOW + 60 * MIN,
                ..Default::default()
            },
        );
        assert_eq!(drop(&later, "pv").unwrap().ready_at, Some(NOW + 80 * MIN));
    }

    #[test]
    fn game_names_match_case_insensitively() {
        let p = plan(
            vec![item("pv", "Valorant", json!({"earnedMinutes": 40}))],
            Opts {
                active_target: "valorant",
                game_order: games(&["VALORANT"]),
                ..Default::default()
            },
        );
        assert_eq!(drops(&p).len(), 1);
        assert!(switches(&p).is_empty());
    }

    #[test]
    fn rows_serialize_like_the_ts_shape() {
        let p = plan(
            vec![item("pv", "Valorant", json!({"earnedMinutes": 40}))],
            Opts::default(),
        );
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["rows"][0]["kind"], "drop");
        assert_eq!(v["rows"][0]["dropId"], "pv");
        assert_eq!(v["rows"][0]["status"], "next");
        assert_eq!(v["doneAt"], json!(NOW + 20 * MIN));
    }
}
