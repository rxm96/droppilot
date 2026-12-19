//! Ports of three small pure helpers from `hooks/watch/`:
//! `gameCooldowns.ts`, `retargetPolicy.ts` and `watchDecision.ts`.

use std::collections::BTreeMap;

use serde::Serialize;

use super::WithCategory;

// --- gameCooldowns -----------------------------------------------------------

/// Trimmed game name → epoch ms until which the game is blocked.
pub type GameCooldownMap = BTreeMap<String, i64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CooldownReason {
    StallNoFarmable,
    StallNoProgress,
    ChannelFetchFailed,
}

/// Monotonic-max upsert: a shorter cooldown never overwrites a longer one.
/// Returns whether the map changed.
pub fn upsert_cooldown(map: &mut GameCooldownMap, game: &str, until: i64) -> bool {
    let game = game.trim();
    if game.is_empty() || map.get(game).is_some_and(|&cur| cur >= until) {
        return false;
    }
    map.insert(game.to_string(), until);
    true
}

pub fn remove_cooldown(map: &mut GameCooldownMap, game: &str) -> bool {
    map.remove(game.trim()).is_some()
}

pub fn next_cooldown_expiry(map: &GameCooldownMap) -> Option<i64> {
    map.values().copied().min()
}

pub fn is_game_in_cooldown(map: &GameCooldownMap, game: &str, now: i64) -> bool {
    let game = game.trim();
    !game.is_empty() && map.get(game).is_some_and(|&until| until > now)
}

/// Hides the suppressed game and cooled-down games from priority orchestration.
/// Items without a game name pass through.
pub fn filter_for_orchestration(
    items: &[WithCategory],
    suppressed_game: &str,
    cooldowns: &GameCooldownMap,
    now: i64,
) -> Vec<WithCategory> {
    items
        .iter()
        .filter(|wc| {
            let game = wc.item.game.trim();
            if game.is_empty() {
                return true;
            }
            if !suppressed_game.is_empty() && game == suppressed_game {
                return false;
            }
            !is_game_in_cooldown(cooldowns, game, now)
        })
        .cloned()
        .collect()
}

// --- retargetPolicy ----------------------------------------------------------

/// The next target after `current_game` in priority order: games after the current
/// one first (wrapping), never the current game or a blocked one; the first
/// actionable candidate, else the first candidate so the engine keeps moving.
pub fn rotate_to_next_priority_target(
    priority_order: &[String],
    current_game: &str,
    is_game_blocked: impl Fn(&str) -> bool,
    is_game_actionable: impl Fn(&str) -> bool,
) -> String {
    let current = current_game.trim();
    let mut ordered: Vec<&str> = Vec::new();
    for g in priority_order.iter().map(|g| g.trim()) {
        if !g.is_empty() && !ordered.contains(&g) {
            ordered.push(g);
        }
    }
    let rotated: Vec<&str> = match ordered.iter().position(|g| *g == current) {
        Some(i) => ordered[i + 1..]
            .iter()
            .chain(ordered[..i].iter())
            .copied()
            .collect(),
        None => ordered,
    };
    let candidates: Vec<&str> = rotated
        .into_iter()
        .filter(|g| *g != current && !is_game_blocked(g))
        .collect();
    candidates
        .iter()
        .find(|g| is_game_actionable(g))
        .or(candidates.first())
        .map(|g| g.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::{test_support::raw_item, Category};
    use serde_json::json;

    fn map(entries: &[(&str, i64)]) -> GameCooldownMap {
        entries.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn cooldown_upserts() {
        let mut m = GameCooldownMap::new();
        assert!(upsert_cooldown(&mut m, "Rust", 1_000));
        assert_eq!(m, map(&[("Rust", 1_000)]));
        let mut m = map(&[("Rust", 5_000)]);
        assert!(!upsert_cooldown(&mut m, "Rust", 1_000));
        assert!(upsert_cooldown(&mut m, "Rust", 9_000));
        assert_eq!(m, map(&[("Rust", 9_000)]));
        let mut m = GameCooldownMap::new();
        assert!(!upsert_cooldown(&mut m, "  ", 1_000));
        assert!(upsert_cooldown(&mut m, " Rust ", 1_000));
        assert_eq!(m, map(&[("Rust", 1_000)]));
        let mut m = map(&[("Dota 2", 5_000)]);
        upsert_cooldown(&mut m, "Rust", 1_000);
        assert_eq!(m, map(&[("Dota 2", 5_000), ("Rust", 1_000)]));
    }

    #[test]
    fn orchestration_filter() {
        let cat = |g: &str| WithCategory {
            item: raw_item(json!({"game": g})),
            category: Category::InProgress,
        };
        let cats = vec![cat("Rust"), cat("Dota 2"), cat(""), cat("PoE")];
        let out = filter_for_orchestration(&cats, "Rust", &map(&[("Dota 2", 5_000)]), 1_000);
        let games: Vec<&str> = out.iter().map(|c| c.item.game.as_str()).collect();
        assert_eq!(games, vec!["", "PoE"]);
        assert_eq!(
            filter_for_orchestration(&cats, "", &GameCooldownMap::new(), 0).len(),
            4
        );
    }

    fn rotate(
        order: &[&str],
        current: &str,
        blocked: &[&str],
        actionable: Option<&[&str]>,
    ) -> String {
        let order: Vec<String> = order.iter().map(|s| s.to_string()).collect();
        rotate_to_next_priority_target(
            &order,
            current,
            |g| blocked.contains(&g),
            |g| actionable.is_none_or(|a| a.contains(&g)),
        )
    }

    #[test]
    fn retarget_rotation() {
        assert_eq!(rotate(&["A", "B", "C"], "B", &[], None), "C");
        assert_eq!(rotate(&["A", "B", "C"], "C", &[], None), "A");
        assert_eq!(rotate(&["A", "B"], "X", &[], None), "A");
        assert_eq!(rotate(&[" A ", "A", "", "B"], "A", &[], None), "B");
        assert_eq!(rotate(&["A", "B", "C"], "A", &["B"], None), "C");
        assert_eq!(rotate(&["A"], "A", &[], None), "");
        assert_eq!(rotate(&["A", "B", "C"], "A", &[], Some(&["C"])), "C");
        assert_eq!(rotate(&["A", "B", "C"], "A", &[], Some(&[])), "B");
        assert_eq!(rotate(&[], "A", &[], None), "");
    }
}
