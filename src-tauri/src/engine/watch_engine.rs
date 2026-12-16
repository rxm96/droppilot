//! Port of `hooks/watch/watchEngine.ts`: the suppression reducer that keeps the
//! auto-watcher from bouncing back to a game the user just stopped or that just
//! stalled. See `docs/watch-engine.md`.
//!
//! In Rust every event carries its time, so the TS `stampWatchEngineEvent`
//! helper (fill in `Date.now()` when missing) has no counterpart.

use serde::Serialize;

pub const STALL_STOP_SUPPRESSION_HOLD_MS: i64 = 60_000;
pub const MANUAL_STOP_SUPPRESSION_HOLD_MS: i64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SuppressionReason {
    ManualStop,
    StallStop,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEngineState {
    pub suppressed_target_game: String,
    pub suppression_reason: Option<SuppressionReason>,
    pub suppressed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEngineEvent {
    TargetManualSet,
    WatchManualStart { watching_game: String },
    WatchStop { active_target_game: String, at: i64 },
    WatchStallStop { active_target_game: String, at: i64 },
    Sync { watching_game: String, now: i64 },
}

fn clear(state: &mut WatchEngineState) {
    *state = WatchEngineState::default();
}

fn suppress(state: &mut WatchEngineState, game: &str, reason: SuppressionReason, at: i64) {
    let game = game.trim();
    if game.is_empty() {
        return;
    }
    *state = WatchEngineState {
        suppressed_target_game: game.to_string(),
        suppression_reason: Some(reason),
        suppressed_at: Some(at),
    };
}

pub fn reduce(state: &WatchEngineState, event: &WatchEngineEvent) -> WatchEngineState {
    let mut next = state.clone();
    match event {
        WatchEngineEvent::TargetManualSet => clear(&mut next),
        WatchEngineEvent::WatchManualStart { watching_game } => {
            let g = watching_game.trim();
            if !g.is_empty() && g == state.suppressed_target_game {
                clear(&mut next);
            }
        }
        WatchEngineEvent::WatchStop {
            active_target_game,
            at,
        } => suppress(
            &mut next,
            active_target_game,
            SuppressionReason::ManualStop,
            *at,
        ),
        WatchEngineEvent::WatchStallStop {
            active_target_game,
            at,
        } => suppress(
            &mut next,
            active_target_game,
            SuppressionReason::StallStop,
            *at,
        ),
        WatchEngineEvent::Sync { watching_game, now } => {
            if state.suppressed_target_game.is_empty() {
                return next;
            }
            let watching = watching_game.trim();
            let since = *now - state.suppressed_at.unwrap_or(*now);
            let same = !watching.is_empty() && watching == state.suppressed_target_game;
            if state.suppression_reason == Some(SuppressionReason::StallStop) {
                // Fixed during the hold; afterwards only while still on the stalled game.
                if since < STALL_STOP_SUPPRESSION_HOLD_MS || same {
                    return next;
                }
                clear(&mut next);
            } else {
                // Another game is watched: clear at once. Idle or same game: wait for the hold.
                let other_game = !watching.is_empty() && !same;
                if other_game || since >= MANUAL_STOP_SUPPRESSION_HOLD_MS {
                    clear(&mut next);
                }
            }
        }
    }
    next
}

pub fn is_target_suppressed(state: &WatchEngineState, active_target_game: &str) -> bool {
    let t = active_target_game.trim();
    !state.suppressed_target_game.is_empty() && !t.is_empty() && state.suppressed_target_game == t
}

/// The target to show and act on; "" when it is suppressed.
pub fn visible_target_game(state: &WatchEngineState, active_target_game: &str) -> String {
    if is_target_suppressed(state, active_target_game) {
        String::new()
    } else {
        active_target_game.trim().to_string()
    }
}

/// Safety clear: never keep watching a game that is now suppressed.
pub fn should_force_clear_watching(state: &WatchEngineState, watching_game: &str) -> bool {
    is_target_suppressed(state, watching_game)
}

/// Gate for the channel autopilot: a suppressed game is never auto-selected (the
/// force clear would undo it and the two would loop until the hold ends).
pub fn can_auto_select_game(state: &WatchEngineState, game: &str, can_watch_target: bool) -> bool {
    can_watch_target && !should_force_clear_watching(state, game)
}

/// When the current suppression's hold ends (to schedule the next `Sync`).
pub fn hold_expires_at(state: &WatchEngineState) -> Option<i64> {
    let at = state.suppressed_at?;
    Some(
        at + match state.suppression_reason? {
            SuppressionReason::ManualStop => MANUAL_STOP_SUPPRESSION_HOLD_MS,
            SuppressionReason::StallStop => STALL_STOP_SUPPRESSION_HOLD_MS,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use WatchEngineEvent::*;

    const FC: &str = "EA Sports FC 26";
    const BF: &str = "Battlefield 6";

    fn init() -> WatchEngineState {
        WatchEngineState::default()
    }
    fn stop(at: i64) -> WatchEngineState {
        reduce(
            &init(),
            &WatchStop {
                active_target_game: FC.into(),
                at,
            },
        )
    }
    fn stall(at: i64) -> WatchEngineState {
        reduce(
            &init(),
            &WatchStallStop {
                active_target_game: FC.into(),
                at,
            },
        )
    }
    fn sync(s: &WatchEngineState, watching: &str, now: i64) -> WatchEngineState {
        reduce(
            s,
            &Sync {
                watching_game: watching.into(),
                now,
            },
        )
    }

    #[test]
    fn stop_suppresses_target() {
        let s = stop(1_000);
        assert_eq!(s.suppressed_target_game, FC);
        assert_eq!(s.suppression_reason, Some(SuppressionReason::ManualStop));
        assert_eq!(s.suppressed_at, Some(1_000));
    }

    #[test]
    fn manual_start_of_same_game_clears() {
        assert_eq!(
            reduce(
                &stop(0),
                &WatchManualStart {
                    watching_game: FC.into()
                }
            ),
            init()
        );
        assert_eq!(
            reduce(
                &stop(0),
                &WatchManualStart {
                    watching_game: BF.into()
                }
            ),
            stop(0)
        );
        assert_eq!(reduce(&stop(0), &TargetManualSet), init());
    }

    #[test]
    fn stall_holds_while_idle_or_target_changes() {
        assert_eq!(sync(&stall(1_000), "", 1_500).suppressed_target_game, FC);
        let s = sync(&stall(1_000), "", 1_500);
        assert_eq!(s.suppression_reason, Some(SuppressionReason::StallStop));
    }

    #[test]
    fn manual_stop_clears_when_another_game_is_watched() {
        assert_eq!(sync(&stop(5_000), BF, 5_001), init());
    }

    #[test]
    fn stall_hold_window() {
        let at = 10_000;
        assert_eq!(
            sync(&stall(at), BF, at + STALL_STOP_SUPPRESSION_HOLD_MS - 1).suppressed_target_game,
            FC
        );
        assert_eq!(
            sync(&stall(at), BF, at + STALL_STOP_SUPPRESSION_HOLD_MS),
            init()
        );
        let still = sync(&stall(at), FC, at + STALL_STOP_SUPPRESSION_HOLD_MS);
        assert_eq!(still.suppressed_at, Some(at));
        assert_eq!(
            sync(&stall(at), "", at + STALL_STOP_SUPPRESSION_HOLD_MS),
            init()
        );
    }

    #[test]
    fn manual_stop_hold_window_when_idle() {
        let at = 5_000;
        assert_eq!(
            sync(&stop(at), "", at + MANUAL_STOP_SUPPRESSION_HOLD_MS - 1).suppressed_target_game,
            FC
        );
        assert_eq!(
            sync(&stop(at), "", at + MANUAL_STOP_SUPPRESSION_HOLD_MS),
            init()
        );
        assert_eq!(
            hold_expires_at(&stop(at)),
            Some(at + MANUAL_STOP_SUPPRESSION_HOLD_MS)
        );
    }

    #[test]
    fn selectors() {
        let s = stall(0);
        assert!(is_target_suppressed(&s, FC));
        assert_eq!(visible_target_game(&s, FC), "");
        assert_eq!(visible_target_game(&s, BF), BF);
        assert!(should_force_clear_watching(&s, FC));
    }

    #[test]
    fn auto_select_gate() {
        let s = reduce(
            &init(),
            &WatchStop {
                active_target_game: "Rust".into(),
                at: 1_000,
            },
        );
        assert!(!can_auto_select_game(&s, "Rust", true));
        assert!(can_auto_select_game(&s, "Dota 2", true));
        assert!(can_auto_select_game(&init(), "Rust", true));
        assert!(!can_auto_select_game(&init(), "Rust", false));
    }
}
