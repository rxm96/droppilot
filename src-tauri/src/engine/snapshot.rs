//! What the UI sees of the engine. Mostly state; of the derivations, the ones the
//! UI would otherwise compute again go out too (target game, channel allowlist).
//! The UI computes what moves with the clock (live drop progress, farm plan).
//! Field names are the renderer's (camelCase).

use serde_json::{json, Value};

use super::state::{Derived, EngineState};

pub fn engine_snapshot(s: &EngineState, d: &Derived) -> Value {
    let c = &s.channels;
    let manual_override = s
        .manual_override
        .as_ref()
        .map(|o| json!({"at": o.at, "game": o.game}));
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
        "progressAnchorByDropId": s.progress_anchors,
        "campaigns": s.campaigns,
        "watching": s.watching,
        "watchStartedAt": s.watch_started_at,
        "watchingSince": s.watching_since.since,
        "lastWatchedChannel": s.last_watched.as_ref().map(|(id, login)| json!({"id": id, "login": login})),
        "autoSelectEnabled": s.auto_select_enabled,
        "watchEngine": s.suppression,
        "cooldowns": s.cooldowns,
        "manualWatchOverride": manual_override,
        "manualPickChannelId": s.manual_pick_channel_id,
        "channelPickerOpen": s.channel_picker_open,
        "activeTargetGame": s.active_target_game,
        "targetGame": d.target_game,
        "displayTargetGame": d.display_target_game,
        "channelAllowlist": d.channel_allowlist,
        "priorityListPreemptionActive": d.priority_list_changed,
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
    use crate::engine::state::{derive, EngineSettings};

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
        assert_eq!(v["channels"]["channels"], json!([]));
        assert_eq!(v["inventoryRefreshNextAt"], json!(0));
        assert_eq!(v["targetGame"], json!(""));
        assert_eq!(v["displayTargetGame"], json!(""));
        assert_eq!(v["channelAllowlist"], Value::Null);
    }
}
