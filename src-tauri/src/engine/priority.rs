//! Port of the pure helpers in `hooks/priority/usePriorityOrchestration.ts`:
//! which games are actionable, the fallback order, the effective priority plan,
//! and which game the engine targets next. Demo mode is a renderer concern and
//! has no counterpart here.

use super::rules::{
    can_earn_drop, earned_minutes, normalize_game_name, required_minutes, same_game_name, Category,
};
use super::WithCategory;
use crate::twitch::service::{InventoryItem, PriorityPlan};
use crate::twitch::utils::InventoryStatus;

pub fn is_game_actionable(
    game: &str,
    with_categories: &[WithCategory],
    allow_upcoming: bool,
) -> bool {
    with_categories.iter().any(|e| {
        same_game_name(&e.item.game, game)
            && can_earn_drop(&e.item, Some(e.category), allow_upcoming)
    })
}

/// Stable partition: games with watch progress first. Keeps auto-selection
/// finishing what it started. Only used for games the user did not rank.
pub fn prefer_started_games(games: Vec<String>, started: &[String]) -> Vec<String> {
    let (mut first, rest): (Vec<String>, Vec<String>) =
        games.into_iter().partition(|g| started.contains(g));
    first.extend(rest);
    first
}

fn is_started_drop(item: &InventoryItem) -> bool {
    item.status == InventoryStatus::Progress
        && can_earn_drop(item, Some(Category::InProgress), false)
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|g| g == value) {
        list.push(value.to_string());
    }
}

pub fn compute_fallback_order(
    with_categories: &[WithCategory],
    allow_upcoming: bool,
) -> Vec<String> {
    let mut order = Vec::new();
    let mut started = Vec::new();
    for e in with_categories {
        if !can_earn_drop(&e.item, Some(e.category), allow_upcoming) || e.item.game.is_empty() {
            continue;
        }
        if e.category == Category::InProgress {
            push_unique(&mut started, &e.item.game);
        }
        push_unique(&mut order, &e.item.game);
    }
    prefer_started_games(order, &started)
}

/// Trimmed and de-duplicated, in order.
pub fn normalize_priority_games(games: &[String]) -> Vec<String> {
    let mut order = Vec::new();
    for g in games.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
        push_unique(&mut order, g);
    }
    order
}

/// Maps typed priority names onto the inventory's spelling (case and outer
/// whitespace ignored), then trims and de-duplicates.
pub fn resolve_priority_game_names(games: &[String], items: &[InventoryItem]) -> Vec<String> {
    let resolved: Vec<String> = games
        .iter()
        .map(|g| {
            items
                .iter()
                .find(|i| same_game_name(&i.game, g))
                .map_or_else(|| g.clone(), |i| i.game.clone())
        })
        .collect();
    normalize_priority_games(&resolved)
}

/// The renderer's live plan: ranked games first (case-insensitive), then the
/// unranked ones with started games ahead of fresh ones.
pub fn build_live_priority_plan(
    items: &[InventoryItem],
    priority_games: &[String],
) -> PriorityPlan {
    let active: Vec<&InventoryItem> = items
        .iter()
        .filter(|i| i.status != InventoryStatus::Claimed)
        .collect();
    let mut available = Vec::new();
    for i in &active {
        push_unique(&mut available, &i.game);
    }
    let find = |g: &str| available.iter().find(|a| same_game_name(a, g)).cloned();
    let mut order = Vec::new();
    for g in priority_games {
        if let Some(a) = find(g) {
            push_unique(&mut order, &a);
        }
    }
    let unranked: Vec<String> = available
        .iter()
        .filter(|g| !order.contains(g))
        .cloned()
        .collect();
    let mut started = Vec::new();
    for i in active.iter().filter(|i| is_started_drop(i)) {
        push_unique(&mut started, &i.game);
    }
    order.extend(prefer_started_games(unranked, &started));
    PriorityPlan {
        missing_priority: priority_games
            .iter()
            .filter(|g| find(g).is_none())
            .cloned()
            .collect(),
        order,
        available_games: available.clone(),
        total_active_drops: active.len(),
    }
}

/// While the inventory is ready the plan is derived from current items and list
/// (so a list edit switches in the same evaluation); otherwise the stored plan.
pub fn effective_priority_plan(
    inventory_ready: bool,
    items: &[InventoryItem],
    priority_games: &[String],
    stored: Option<&PriorityPlan>,
) -> Option<PriorityPlan> {
    if inventory_ready {
        Some(build_live_priority_plan(items, priority_games))
    } else {
        stored.cloned()
    }
}

pub fn compute_priority_order(
    obey_priority: bool,
    plan: Option<&PriorityPlan>,
    priority_games: &[String],
    fallback_order: &[String],
    strict_priority_games: &[String],
) -> Vec<String> {
    if obey_priority {
        // Strict mode: only games the user listed.
        return strict_priority_games.to_vec();
    }
    match plan {
        Some(p) if !p.order.is_empty() => p.order.clone(),
        _ if !priority_games.is_empty() => priority_games.to_vec(),
        _ => fallback_order.to_vec(),
    }
}

pub fn compute_best_actionable_game(
    priority_order: &[String],
    fallback_order: &[String],
    with_categories: &[WithCategory],
    obey_priority: bool,
    allow_upcoming: bool,
) -> String {
    let actionable = |g: &&String| is_game_actionable(g, with_categories, allow_upcoming);
    if let Some(g) = priority_order.iter().find(actionable) {
        return g.clone();
    }
    if obey_priority {
        return String::new();
    }
    fallback_order
        .iter()
        .find(actionable)
        .cloned()
        .unwrap_or_default()
}

/// Whether the user ranked `game` above `other`: `game` is on the list, and `other`
/// is below it or not on it. Games the user did not rank are never "above".
pub fn is_ranked_above(priority_games: &[String], game: &str, other: &str) -> bool {
    let rank = |g: &str| priority_games.iter().position(|p| same_game_name(p, g));
    match (rank(game), rank(other)) {
        (Some(a), Some(b)) => a < b,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// Whether the engine stands between two drops of `game`: the drop it was farming
/// (`last_active_drop_id`) is fully watched, claimable, claimed or gone.
pub fn is_at_drop_boundary(
    items: &[InventoryItem],
    game: &str,
    last_active_drop_id: Option<&str>,
) -> bool {
    let Some(id) = last_active_drop_id else {
        return false;
    };
    match items.iter().find(|i| i.id == id) {
        Some(i) if same_game_name(&i.game, game) => {
            let required = required_minutes(i);
            i.status == InventoryStatus::Claimed
                || i.is_claimable
                || (required > 0.0 && earned_minutes(i) >= required)
        }
        // Another game's drop says nothing about this one.
        Some(_) => false,
        None => true,
    }
}

#[derive(Debug, Clone, Default)]
pub struct NextTargetInput<'a> {
    pub inventory_ready: bool,
    pub active_target_game: &'a str,
    pub best_actionable_game: &'a str,
    pub obey_priority: bool,
    pub with_categories: &'a [WithCategory],
    pub watching_game: &'a str,
    pub allow_upcoming: bool,
    pub allow_strict_preemption_while_watching: bool,
    pub allow_priority_list_preemption: bool,
    /// The user's list, to tell whether the best game is ranked above the target.
    pub priority_games: &'a [String],
    /// The drop the engine was farming on the target is done (`is_at_drop_boundary`).
    pub at_drop_boundary: bool,
}

pub fn compute_next_active_target_game(i: &NextTargetInput) -> String {
    let current = i.active_target_game;
    let best = i.best_actionable_game;
    if !i.inventory_ready {
        return current.to_string();
    }
    let current_has_drops =
        !current.is_empty() && is_game_actionable(current, i.with_categories, i.allow_upcoming);
    if best.is_empty() {
        // Strict mode with nothing allowed: keeping the old target causes
        // clear/reselect loops.
        return if !i.obey_priority && current_has_drops {
            current.to_string()
        } else {
            String::new()
        };
    }
    if current.is_empty() || !current_has_drops {
        return best.to_string();
    }
    if best == current {
        return current.to_string();
    }
    // A game the user ranked higher that can be farmed again (its cooldown ended,
    // its campaign started) takes over when nothing is watched, and between two
    // drops. Never in the middle of a drop: that would bounce.
    let watching_current = !i.watching_game.is_empty() && i.watching_game == current;
    let ranking_applies = is_ranked_above(i.priority_games, best, current)
        && (!watching_current || i.at_drop_boundary);
    if !i.obey_priority {
        return if i.allow_priority_list_preemption || ranking_applies {
            best.to_string()
        } else {
            current.to_string()
        };
    }
    // Strict mode: a watched target stays until its drop is done (unless the list
    // was reordered).
    if watching_current && !i.allow_strict_preemption_while_watching && !ranking_applies {
        return current.to_string();
    }
    best.to_string()
}

/// Key of the user's list (case-insensitive), to detect list edits. An inventory
/// load that only changes spelling does not change it.
pub fn priority_list_key(priority_games: &[String]) -> String {
    normalize_priority_games(priority_games)
        .iter()
        .map(|g| normalize_game_name(g))
        .collect::<Vec<_>>()
        .join("|")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::{merge, raw_item};
    use serde_json::{json, Value};
    use Category::*;

    fn item(id: &str, game: &str, over: Value) -> InventoryItem {
        let mut base = json!({"id": id, "game": game, "title": "Drop 1", "requiredMinutes": 60,
            "earnedMinutes": 0, "status": "locked"});
        merge(&mut base, over);
        raw_item(base)
    }

    fn wc(item: InventoryItem, category: Category) -> WithCategory {
        WithCategory { item, category }
    }

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| x.to_string()).collect()
    }

    fn plan(order: &[&str]) -> PriorityPlan {
        PriorityPlan {
            order: s(order),
            available_games: vec![],
            missing_priority: vec![],
            total_active_drops: 0,
        }
    }

    fn next(i: NextTargetInput) -> String {
        compute_next_active_target_game(&NextTargetInput {
            inventory_ready: true,
            ..i
        })
    }

    #[test]
    fn normalizes_priority_games() {
        assert_eq!(
            normalize_priority_games(&s(&["  A ", "A", "", " B ", "B"])),
            ["A", "B"]
        );
    }

    #[test]
    fn fallback_order_from_actionable_drops() {
        let list = vec![
            wc(item("a1", "A", json!({})), InProgress),
            wc(item("b1", "B", json!({})), Upcoming),
            wc(item("a2", "A", json!({})), Upcoming),
            wc(item("c1", "C", json!({})), Finished),
        ];
        assert_eq!(compute_fallback_order(&list, false), ["A"]);
        let list = vec![
            wc(item("a1", "A", json!({})), InProgress),
            wc(item("b1", "B", json!({})), Upcoming),
        ];
        assert_eq!(compute_fallback_order(&list, true), ["A", "B"]);
    }

    #[test]
    fn priority_order_sources() {
        assert_eq!(
            compute_priority_order(
                true,
                Some(&plan(&["X"])),
                &s(&["A"]),
                &s(&["B"]),
                &s(&["A", "C"])
            ),
            ["A", "C"]
        );
        assert_eq!(
            compute_priority_order(false, Some(&plan(&["P"])), &s(&["A"]), &s(&["B"]), &[]),
            ["P"]
        );
        assert_eq!(
            compute_priority_order(false, Some(&plan(&[])), &s(&["A"]), &s(&["B"]), &[]),
            ["A"]
        );
        assert_eq!(
            compute_priority_order(false, None, &[], &s(&["B"]), &[]),
            ["B"]
        );
    }

    #[test]
    fn best_actionable_game() {
        let list = vec![
            wc(item("a1", "A", json!({})), InProgress),
            wc(item("b1", "B", json!({})), Upcoming),
        ];
        assert_eq!(
            compute_best_actionable_game(&s(&["B", "A"]), &s(&["A"]), &list, false, false),
            "A"
        );
        assert_eq!(
            compute_best_actionable_game(&s(&["C"]), &s(&["B", "A"]), &list, false, false),
            "A"
        );
        assert_eq!(
            compute_best_actionable_game(&s(&["C"]), &s(&["A"]), &list[..1], true, false),
            ""
        );
    }

    #[test]
    fn next_target_rules() {
        let list = vec![
            wc(item("a1", "A", json!({})), InProgress),
            wc(item("b1", "B", json!({})), Upcoming),
        ];
        let base = NextTargetInput {
            with_categories: &list,
            best_actionable_game: "B",
            ..Default::default()
        };
        assert_eq!(next(base.clone()), "B");
        assert_eq!(
            next(NextTargetInput {
                active_target_game: "A",
                ..base.clone()
            }),
            "A"
        );
        assert_eq!(
            next(NextTargetInput {
                active_target_game: "A",
                allow_priority_list_preemption: true,
                ..base.clone()
            }),
            "B"
        );
        assert_eq!(
            next(NextTargetInput {
                active_target_game: "A",
                obey_priority: true,
                ..base.clone()
            }),
            "B"
        );
        // not ready: unchanged
        assert_eq!(
            compute_next_active_target_game(&NextTargetInput {
                active_target_game: "A",
                best_actionable_game: "B",
                obey_priority: true,
                ..Default::default()
            }),
            "A"
        );
    }

    #[test]
    fn strict_mode_watching_preemption() {
        let list = vec![
            wc(item("a1", "A", json!({})), InProgress),
            wc(item("b1", "B", json!({})), InProgress),
        ];
        let base = NextTargetInput {
            with_categories: &list,
            active_target_game: "B",
            best_actionable_game: "A",
            obey_priority: true,
            watching_game: "B",
            ..Default::default()
        };
        assert_eq!(next(base.clone()), "B");
        assert_eq!(
            next(NextTargetInput {
                allow_strict_preemption_while_watching: true,
                ..base
            }),
            "A"
        );
    }

    #[test]
    fn ranking_helpers() {
        let list = s(&["A", "B"]);
        assert!(is_ranked_above(&list, "A", "B"));
        assert!(is_ranked_above(&list, " a ", "b"));
        assert!(!is_ranked_above(&list, "B", "A"));
        assert!(!is_ranked_above(&list, "A", "A"));
        // A ranked game is above an unranked one, never the other way round.
        assert!(is_ranked_above(&list, "B", "Unranked"));
        assert!(!is_ranked_above(&list, "Unranked", "B"));
        assert!(!is_ranked_above(&list, "Unranked", "Other"));

        let items = vec![
            item(
                "mid",
                "B",
                json!({"status": "progress", "earnedMinutes": 30}),
            ),
            item(
                "full",
                "B",
                json!({"status": "progress", "earnedMinutes": 60}),
            ),
            item("ready", "B", json!({"isClaimable": true})),
            item("claimed", "B", json!({"status": "claimed"})),
            item("other", "A", json!({"status": "claimed"})),
        ];
        let boundary = |id| is_at_drop_boundary(&items, "B", id);
        assert!(!boundary(None));
        assert!(!boundary(Some("mid")));
        assert!(boundary(Some("full")));
        assert!(boundary(Some("ready")));
        assert!(boundary(Some("claimed")));
        assert!(boundary(Some("gone")));
        assert!(!boundary(Some("other")));
    }

    /// Ranked [A, B]: the engine is on B (A stalled or had not started) and A can
    /// be farmed again.
    #[test]
    fn a_higher_ranked_game_takes_over_between_drops() {
        let list = vec![
            wc(started("a1", "A"), InProgress),
            wc(started("b1", "B"), InProgress),
        ];
        let ranked = s(&["A", "B"]);
        for obey_priority in [false, true] {
            let base = NextTargetInput {
                with_categories: &list,
                active_target_game: "B",
                best_actionable_game: "A",
                priority_games: &ranked,
                obey_priority,
                ..Default::default()
            };
            // Nothing watched: A at once.
            assert_eq!(next(base.clone()), "A");
            // In the middle of a drop of B: stay.
            let watching = NextTargetInput {
                watching_game: "B",
                ..base.clone()
            };
            assert_eq!(next(watching.clone()), "B");
            // The drop of B is done: A.
            assert_eq!(
                next(NextTargetInput {
                    at_drop_boundary: true,
                    ..watching
                }),
                "A"
            );
        }
    }

    #[test]
    fn the_ranking_never_pulls_the_engine_down_or_to_an_unranked_game() {
        let list = vec![
            wc(started("a1", "A"), InProgress),
            wc(started("b1", "B"), InProgress),
            wc(started("u1", "Unranked"), InProgress),
        ];
        let ranked = s(&["A", "B"]);
        let on = |current: &'static str, best: &'static str| {
            next(NextTargetInput {
                with_categories: &list,
                active_target_game: current,
                best_actionable_game: best,
                priority_games: &ranked,
                at_drop_boundary: true,
                ..Default::default()
            })
        };
        // On A while A cools down elsewhere is not a case; on A, B never wins.
        assert_eq!(on("A", "B"), "A");
        // Unranked games keep the old rule: finish what was started.
        assert_eq!(on("Unranked", "Unranked"), "Unranked");
        assert_eq!(on("B", "Unranked"), "B");
        // A ranked game wins over an unranked target.
        assert_eq!(on("Unranked", "B"), "B");
        // Without a list nothing preempts.
        assert_eq!(
            next(NextTargetInput {
                with_categories: &list,
                active_target_game: "B",
                best_actionable_game: "A",
                at_drop_boundary: true,
                ..Default::default()
            }),
            "B"
        );
    }

    #[test]
    fn clears_target_without_actionable_games() {
        for (status, cat) in [("progress", InProgress), ("claimed", Finished)] {
            let list = vec![wc(item("a1", "A", json!({"status": status})), cat)];
            assert_eq!(
                next(NextTargetInput {
                    with_categories: &list,
                    active_target_game: "A",
                    obey_priority: true,
                    ..Default::default()
                }),
                ""
            );
        }
    }

    #[test]
    fn upcoming_actionability() {
        let up = |over| vec![wc(item("a1", "A", over), Upcoming)];
        assert!(!is_game_actionable(
            "A",
            &up(json!({"startsAt": "2026-02-14T00:00:00Z"})),
            false
        ));
        assert!(is_game_actionable("A", &up(json!({})), true));
        assert!(!is_game_actionable(
            "A",
            &up(json!({"requiredMinutes": 0})),
            true
        ));
        assert!(!is_game_actionable(
            "A",
            &up(json!({"blockingReasonHints": ["preconditions_not_met"]})),
            true
        ));
    }

    fn fresh(id: &str, game: &str, over: Value) -> InventoryItem {
        let mut base = json!({"linked": true});
        merge(&mut base, over);
        item(id, game, base)
    }

    fn started(id: &str, game: &str) -> InventoryItem {
        item(
            id,
            game,
            json!({"status": "progress", "earnedMinutes": 20, "linked": true}),
        )
    }

    #[test]
    fn fresh_linked_campaigns() {
        let list = vec![
            wc(fresh("a1", "A", json!({})), Upcoming),
            wc(fresh("b1", "B", json!({"linked": false})), Upcoming),
        ];
        assert!(is_game_actionable("A", &list, false));
        assert!(!is_game_actionable("B", &list, false));

        let list = vec![
            wc(
                fresh(
                    "a2",
                    "A",
                    json!({"blocked": true, "blockingReasonHints": ["missing_prerequisite_drops:a1"]}),
                ),
                Upcoming,
            ),
            wc(
                fresh(
                    "b1",
                    "B",
                    json!({"blocked": true, "blockingReasonHints": ["campaign_not_started"]}),
                ),
                Upcoming,
            ),
        ];
        assert!(!is_game_actionable("A", &list, false));
        assert!(!is_game_actionable("B", &list, false));

        let list = vec![
            wc(fresh("u1", "Unlisted", json!({})), Upcoming),
            wc(fresh("l1", "Listed", json!({})), Upcoming),
        ];
        assert_eq!(
            compute_best_actionable_game(&s(&["Listed"]), &s(&["Unlisted"]), &list, true, false),
            "Listed"
        );
        assert_eq!(
            compute_best_actionable_game(&s(&["Other"]), &s(&["Unlisted"]), &list, true, false),
            ""
        );

        let list = vec![
            wc(fresh("a1", "A", json!({})), Upcoming),
            wc(started("b1", "B"), InProgress),
        ];
        let best = compute_best_actionable_game(&s(&["A", "B"]), &[], &list, true, false);
        assert_eq!(best, "A");
        assert_eq!(
            next(NextTargetInput {
                with_categories: &list,
                active_target_game: "B",
                best_actionable_game: &best,
                obey_priority: true,
                watching_game: "B",
                ..Default::default()
            }),
            "B"
        );
    }

    #[test]
    fn started_games_rank_ahead_of_fresh_ones() {
        let items = vec![
            fresh("f1", "Fresh", json!({})),
            started("s1", "Started"),
            fresh("p1", "Ranked", json!({})),
            fresh("z1", "Fresh2", json!({})),
        ];
        assert_eq!(
            build_live_priority_plan(&items, &s(&["Ranked"])).order,
            ["Ranked", "Started", "Fresh", "Fresh2"]
        );
        let list = vec![
            wc(items[0].clone(), Upcoming),
            wc(items[1].clone(), InProgress),
            wc(items[3].clone(), Upcoming),
        ];
        let fallback = compute_fallback_order(&list, false);
        assert_eq!(fallback, ["Started", "Fresh", "Fresh2"]);
        assert_eq!(
            compute_best_actionable_game(&s(&["Fresh", "Started"]), &fallback, &list, false, false),
            "Fresh"
        );
    }

    #[test]
    fn list_edit_switches_in_the_same_evaluation() {
        let items = vec![
            item(
                "a1",
                "A",
                json!({"status": "progress", "earnedMinutes": 10}),
            ),
            item(
                "b1",
                "B",
                json!({"status": "progress", "earnedMinutes": 10}),
            ),
        ];
        let list: Vec<WithCategory> = items.iter().map(|i| wc(i.clone(), InProgress)).collect();
        let stale = build_live_priority_plan(&items, &s(&["A", "B"]));
        let games = s(&["B", "A"]);
        let effective = effective_priority_plan(true, &items, &games, Some(&stale));
        let fallback = compute_fallback_order(&list, false);
        let order = compute_priority_order(false, effective.as_ref(), &games, &fallback, &games);
        let best = compute_best_actionable_game(&order, &fallback, &list, false, false);
        assert_eq!(
            next(NextTargetInput {
                with_categories: &list,
                active_target_game: "A",
                best_actionable_game: &best,
                watching_game: "A",
                allow_priority_list_preemption: true,
                ..Default::default()
            }),
            "B"
        );
        assert_eq!(
            effective_priority_plan(false, &[], &games, Some(&stale)),
            Some(stale)
        );
        assert_ne!(
            priority_list_key(&s(&["A", "B"])),
            priority_list_key(&games)
        );
        assert_eq!(
            priority_list_key(&s(&[" a", "B "])),
            priority_list_key(&s(&["A", "b"]))
        );
    }

    #[test]
    fn game_name_matching() {
        let items = vec![item(
            "v1",
            "VALORANT",
            json!({"status": "progress", "earnedMinutes": 5}),
        )];
        assert_eq!(
            resolve_priority_game_names(&s(&[" valorant ", "VALORANT", "Other"]), &items),
            ["VALORANT", "Other"]
        );
        let plan = build_live_priority_plan(&items, &s(&["valorant"]));
        assert_eq!(plan.order[0], "VALORANT");
        assert!(plan.missing_priority.is_empty());
        assert!(is_game_actionable(
            "valorant",
            &[wc(items[0].clone(), InProgress)],
            false
        ));
    }
}
