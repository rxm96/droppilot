//! What the UI sees of the engine. Mostly state; of the derivations, the ones the
//! UI would otherwise compute again go out too (target game, channel allowlist,
//! the target's drops). The UI computes what moves with the clock (the minutes
//! watched since a drop's anchor, farm plan).
//! Field names are the renderer's (camelCase).

use serde_json::{json, Value};

use super::state::{Derived, EngineState};
use super::target::TargetDrops;
use super::watch_engine::hold_expires_at;
use crate::twitch::utils::InventoryStatus;

/// The target's drops as the overview shows them. The active drop goes out
/// without its remaining minutes: they change with the clock, and the UI counts
/// them from `progressAnchorAt` (`liveActiveDrop` in `useTargetDrops.ts`).
fn target_drops(t: &TargetDrops) -> Value {
    let claimed = t
        .target_drops
        .iter()
        .filter(|d| d.status == InventoryStatus::Claimed)
        .count();
    json!({
        "totalDrops": t.target_drops.len(),
        "claimedDrops": claimed,
        "canWatchTarget": t.can_watch_target,
        "activeDrop": t.active_drop_info.as_ref().map(|a| json!({
            "id": a.id,
            "title": a.title,
            "requiredMinutes": a.required_minutes,
            "earnedMinutes": a.earned_minutes,
            "progressAnchorAt": a.progress_anchor_at,
        })),
    })
}

pub fn engine_snapshot(s: &EngineState, d: &Derived) -> Value {
    let c = &s.channels;
    let stall_tracker = s.stall_tracker.as_ref().map(|t| {
        json!({
            "key": t.key,
            "lastEarnedMinutes": t.last_earned_minutes,
            "lastProgressAt": t.last_progress_at,
            "lastActionAt": t.last_action_at,
            "recoveryCount": t.recovery_count,
            "triedChannelIds": t.tried_channel_ids,
            "lastSwitchAt": t.last_switch_at,
        })
    });
    let inventory_ready = s.inventory_ready();
    json!({
        "inventory": s.inventory,
        "inventoryFetchedAt": s.inventory_fetched_at,
        "inventoryRefreshing": s.inventory_fetch_in_flight && inventory_ready,
        "campaigns": s.campaigns,
        "watching": s.watching,
        "watchingSince": s.watching_since.since,
        "autoSelectEnabled": s.auto_select_enabled,
        "watchEngine": s.suppression,
        "suppressionHoldUntil": hold_expires_at(&s.suppression),
        "cooldowns": s.cooldowns,
        "manualPickChannelId": s.manual_pick_channel_id,
        "activeTargetGame": s.active_target_game,
        "targetGame": d.target_game,
        "displayTargetGame": d.display_target_game,
        "channelAllowlist": d.channel_allowlist,
        "targetDrops": target_drops(&d.target),
        "channels": {
            "channels": c.channels,
            "game": c.game,
            "loading": c.loading,
            "refreshing": c.refreshing,
            "error": c.error,
            "diff": c.diff,
            "autoSwitch": c.auto_switch,
        },
        "watchStats": {
            "lastOk": s.watch_stats.last_ok,
            "lastError": s.watch_stats.last_error,
            "nextAt": s.watch_stats.next_at,
        },
        "inventoryRefreshNextAt": if s.timers.refresh_mode.is_some() { s.timers.refresh_next_at } else { 0 },
        "stallTracker": stall_tracker,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::effects::settle;
    use crate::engine::inventory::InventoryState;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::state::{derive, AuthStatus, EngineSettings};
    use crate::engine::watch_engine::{
        reduce, WatchEngineEvent, MANUAL_STOP_SUPPRESSION_HOLD_MS, STALL_STOP_SUPPRESSION_HOLD_MS,
    };
    use crate::engine::Watching;

    #[test]
    fn snapshot_has_the_renderer_shape() {
        let mut s = EngineState::new(EngineSettings::default());
        settle(&mut s, 0);
        let v = engine_snapshot(&s, &derive(&s, 0));
        assert_eq!(v["inventory"], json!({"status": "idle"}));
        assert_eq!(v["watching"], Value::Null);
        assert_eq!(v["autoSelectEnabled"], json!(true));
        assert_eq!(
            v["watchEngine"],
            json!({"suppressedTargetGame": "", "suppressionReason": null, "suppressedAt": null})
        );
        assert_eq!(v["suppressionHoldUntil"], Value::Null);
        assert_eq!(v["channels"]["channels"], json!([]));
        assert_eq!(v["inventoryRefreshNextAt"], json!(0));
        assert_eq!(v["targetGame"], json!(""));
        assert_eq!(v["displayTargetGame"], json!(""));
        assert_eq!(v["channelAllowlist"], Value::Null);
        assert_eq!(
            v["targetDrops"],
            json!({"totalDrops": 0, "claimedDrops": 0, "canWatchTarget": false, "activeDrop": null})
        );
    }

    /// The overview counts down to the end of a hold. Only the engine knows how
    /// long a hold is.
    #[test]
    fn a_suppression_goes_out_with_the_end_of_its_hold() {
        let mut s = EngineState::new(EngineSettings::default());
        let hold_until =
            |s: &EngineState| engine_snapshot(s, &derive(s, 2_000))["suppressionHoldUntil"].clone();
        let stop = |at| WatchEngineEvent::WatchStop {
            active_target_game: "A".into(),
            at,
        };
        s.suppression = reduce(&s.suppression, &stop(1_000));
        assert_eq!(
            hold_until(&s),
            json!(1_000 + MANUAL_STOP_SUPPRESSION_HOLD_MS)
        );
        s.suppression = reduce(
            &s.suppression,
            &WatchEngineEvent::WatchStallStop {
                active_target_game: "A".into(),
                at: 1_000,
            },
        );
        assert_eq!(
            hold_until(&s),
            json!(1_000 + STALL_STOP_SUPPRESSION_HOLD_MS)
        );
    }

    #[test]
    fn target_drops_go_out_without_the_clock() {
        let item = |id: &str, earned: i64, status: &str| {
            raw_item(
                json!({"id": id, "game": "A", "title": id, "requiredMinutes": 60,
                "earnedMinutes": earned, "status": status, "linked": true}),
            )
        };
        let mut s = EngineState::new(EngineSettings::default());
        s.auth = AuthStatus::Ok;
        s.inventory = InventoryState::Ready {
            items: vec![item("done", 60, "claimed"), item("open", 10, "progress")],
        };
        s.inventory_fetched_at = Some(1_000);
        s.active_target_game = "A".into();
        let idle = json!({"totalDrops": 2, "claimedDrops": 1, "canWatchTarget": true,
            "activeDrop": {"id": "open", "title": "open", "requiredMinutes": 60.0,
                "earnedMinutes": 10.0, "progressAnchorAt": null}});
        assert_eq!(engine_snapshot(&s, &derive(&s, 2_000))["targetDrops"], idle);

        // Watching: the anchor says from when minutes count. Time passing alone
        // changes nothing, so no event goes to the UI every tick.
        s.watching = Some(Watching {
            game: "A".into(),
            ..Default::default()
        });
        let at = |now| engine_snapshot(&s, &derive(&s, now))["targetDrops"].clone();
        assert_eq!(at(2_000)["activeDrop"]["progressAnchorAt"], json!(1_000));
        assert_eq!(at(2_000), at(600_000));
    }
}
