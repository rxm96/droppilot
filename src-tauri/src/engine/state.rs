//! Step 1 of the engine loop:
//! the engine's state and the values derived from it, i.e. the `useMemo`s of
//! `useAppModel` and the hooks it composes. `derive` is pure; the effects that
//! change the state come in `effects.rs`.

use std::collections::BTreeMap;

use super::channels::{
    build_channel_allowlist, ChannelAllowlist, ChannelDiff, ManualWatchOverride,
};
use super::claim::ClaimEngine;
use super::inventory::{InventoryState, PubSubReconciler};
use super::policy::{filter_for_orchestration, GameCooldownMap};
use super::priority::{
    compute_best_actionable_game, compute_fallback_order, compute_priority_order,
    effective_priority_plan, is_at_drop_boundary, priority_list_key, resolve_priority_game_names,
};
use super::rules::{get_category, unlock_chained_drops};
use super::stall::{NoFarmableMarker, WatchConfirmationProbe, WatchStallTracker};
use super::target::{compute_target_drops, TargetDrops, TargetDropsInput};
use super::watch_engine::{
    can_auto_select_game, should_force_clear_watching, visible_target_game, SuppressionReason,
    WatchEngineState,
};
use super::watch_session::WatchingSince;
use super::{Watching, WithCategory};
use crate::twitch::service::{ChannelInfo, InventoryItem, PriorityPlan};

/// The settings the engine reads (subset of `settings.json`, legacy defaults).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineSettings {
    pub priority_games: Vec<String>,
    pub obey_priority: bool,
    pub auto_claim: bool,
    pub auto_select: bool,
    pub auto_switch: bool,
    pub allow_unlinked_games: bool,
    pub enable_badges_emotes: bool,
    pub refresh_min_ms: i64,
    pub refresh_max_ms: i64,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            priority_games: vec![],
            obey_priority: false,
            auto_claim: true,
            auto_select: true,
            auto_switch: true,
            allow_unlinked_games: false,
            enable_badges_emotes: false,
            refresh_min_ms: 3_600_000,
            refresh_max_ms: 4_200_000,
        }
    }
}

impl EngineSettings {
    /// The engine part of a `settings.json` (same rules as `settingsSchema.ts`:
    /// wrong types fall back to the default, the refresh pair is clamped).
    pub fn from_settings_json(v: &serde_json::Value) -> Self {
        let d = Self::default();
        let flag = |k: &str, def: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(def);
        let num = |k: &str, def: i64| {
            v.get(k)
                .and_then(|x| x.as_f64())
                .filter(|x| x.is_finite())
                .map_or(def, |x| x as i64)
        };
        let priority_games = v
            .get("priorityGames")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|g| g.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let (min, max) = (
            num("refreshMinMs", d.refresh_min_ms),
            num("refreshMaxMs", d.refresh_max_ms),
        );
        let refresh_min_ms = MIN_REFRESH_SETTING_MS.max(min.min(max));
        Self {
            priority_games,
            obey_priority: flag("obeyPriority", d.obey_priority),
            auto_claim: flag("autoClaim", d.auto_claim),
            auto_select: flag("autoSelect", d.auto_select),
            auto_switch: flag("autoSwitch", d.auto_switch),
            allow_unlinked_games: flag("allowUnlinkedGames", d.allow_unlinked_games),
            enable_badges_emotes: flag("enableBadgesEmotes", d.enable_badges_emotes),
            refresh_min_ms,
            refresh_max_ms: refresh_min_ms.max(max),
        }
    }
}

const MIN_REFRESH_SETTING_MS: i64 = 3_600_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AuthStatus {
    #[default]
    Unknown,
    Ok,
}

/// Channel list for the displayed target (`useChannelStore` + `useChannelFetch` refs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChannelStore {
    pub channels: Vec<ChannelInfo>,
    /// Game the list was fetched for ("" = none yet).
    pub game: String,
    pub loading: bool,
    pub refreshing: bool,
    pub error: Option<String>,
    pub diff: Option<ChannelDiff>,
    pub fetched_at: Option<i64>,
    pub auto_switch: Option<AutoSwitchInfo>,
    /// Games with a fetch in flight.
    pub in_flight: Vec<String>,
    pub request_seq: u64,
    pub latest_applied_request: u64,
    pub allowlist_key: String,
    pub last_tracked_game: String,
    pub tracker_cleared: bool,
    /// Failed fetches in a row for the current target (reset on success or a new target).
    pub failures: u32,
    /// After a failed fetch: no unforced fetch before this time.
    pub retry_at: Option<i64>,
    /// Failures in a row that a retry will not fix (the game has no Twitch directory).
    pub permanent_failures: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChannelRef {
    pub id: String,
    pub name: String,
}

/// Last autopilot channel switch (`AutoSwitchInfo`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AutoSwitchInfo {
    pub at: i64,
    pub reason: super::channels::SwitchReason,
    pub from: Option<ChannelRef>,
    pub to: ChannelRef,
}

/// Watch ping bookkeeping (`WatchStats` + the minute credit counter).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WatchStats {
    pub last_ok: i64,
    pub last_error: Option<String>,
    /// `TwitchError::code` of `last_error`, for a translated alert.
    pub last_error_code: Option<&'static str>,
    pub next_at: i64,
    pub ok_pings_since_credit: u32,
    /// `watch_ping_key` the loop currently runs for ("" = stopped).
    pub key: String,
}

#[derive(Debug, Default)]
pub struct EngineState {
    pub settings: EngineSettings,
    pub auth: AuthStatus,

    // inventory (useInventory)
    pub inventory: InventoryState,
    pub inventory_fetched_at: Option<i64>,
    pub progress_anchors: BTreeMap<String, i64>,
    pub inventory_total_minutes: Option<f64>,
    /// Shared with the async claim tasks, which lock it only between awaits.
    pub claim_engine: std::sync::Arc<std::sync::Mutex<ClaimEngine>>,
    pub reconciler: PubSubReconciler,

    // watching (useWatchingController, useWatchSessionMeta, useWatchingSince)
    pub watching: Option<Watching>,
    pub watch_started_at: Option<i64>,
    pub watching_since: WatchingSince,
    pub watch_stats: WatchStats,
    /// Last channel watched (`id`, lowercase login) so Resume can return to it.
    pub last_watched: Option<(String, String)>,

    // engine (useWatchEngine, cooldowns, autopilot switches)
    pub suppression: WatchEngineState,
    pub cooldowns: GameCooldownMap,
    pub auto_select_enabled: bool,
    pub manual_override: Option<ManualWatchOverride>,
    pub manual_pick_channel_id: Option<String>,
    pub channel_picker_open: bool,

    // priority (usePriorityOrchestration)
    pub priority_plan: Option<PriorityPlan>,
    pub active_target_game: String,
    pub last_priority_list_key: String,

    // channels
    pub channels: ChannelStore,

    // stall recovery and target drops
    pub stall_tracker: Option<WatchStallTracker>,
    /// The channel the log last named as watched.
    pub logged_watching_id: Option<String>,
    pub confirmation_probe: Option<WatchConfirmationProbe>,
    pub no_farmable: Option<NoFarmableMarker>,
    pub sticky_active_drop_id: Option<String>,
    pub claim_probe_last_at: i64,

    // timers (see timers.rs)
    pub timers: super::timers::Timers,
    /// Last server confirmation of drop progress (PubSub event or poll).
    pub last_progress_update_at: i64,
    pub campaigns: Vec<crate::twitch::utils::CampaignInfo>,

    // inventory fetch bookkeeping
    pub inventory_fetch_in_flight: bool,
    /// A fetch was requested while one was in flight.
    pub inventory_fetch_queued: bool,
    /// Failed inventory fetches in a row (reset on success and on logout). While
    /// above 0, only the retry timer and the user fetch (`inventory_backing_off`).
    pub inventory_failures: u32,
}

impl EngineState {
    pub fn new(settings: EngineSettings) -> Self {
        let key = priority_list_key(&settings.priority_games);
        Self {
            auto_select_enabled: settings.auto_select,
            last_priority_list_key: key,
            settings,
            ..Default::default()
        }
    }

    pub fn is_linked(&self) -> bool {
        self.auth == AuthStatus::Ok
    }

    pub fn inventory_items(&self) -> &[InventoryItem] {
        self.inventory.items().unwrap_or(&[])
    }

    pub fn inventory_ready(&self) -> bool {
        matches!(self.inventory, InventoryState::Ready { .. })
    }

    pub fn watching_game(&self) -> &str {
        self.watching.as_ref().map_or("", |w| w.game.as_str())
    }
}

/// Everything `useAppModel` memoizes from the state.
#[derive(Debug, Clone)]
pub struct Derived {
    pub orchestration_categories: Vec<WithCategory>,
    pub priority_list_key: String,
    pub priority_list_changed: bool,
    pub priority_order: Vec<String>,
    pub best_actionable_game: String,
    /// The drop the engine was farming on the target is done: the point where a
    /// higher-ranked game may take over while watching.
    pub at_drop_boundary: bool,
    /// Target after suppression ("" while suppressed).
    pub target_game: String,
    /// Target whose channels and drops are shown (keeps a manually stopped game).
    pub display_target_game: String,
    pub should_clear_suppressed_watching: bool,
    pub target: TargetDrops,
    pub channel_allowlist: Option<ChannelAllowlist>,
    pub can_auto_select_target: bool,
}

pub fn derive(s: &EngineState, now: i64) -> Derived {
    let settings = &s.settings;
    let unlocked = unlock_chained_drops(
        s.inventory_items(),
        settings.auto_claim,
        &s.progress_anchors,
        now,
    );
    let items = unlocked.as_deref().unwrap_or(s.inventory_items());
    let with_categories: Vec<WithCategory> = items
        .iter()
        .map(|item| WithCategory {
            category: get_category(
                item,
                s.is_linked(),
                settings.enable_badges_emotes,
                settings.allow_unlinked_games,
                now,
            ),
            item: item.clone(),
        })
        .collect();

    let stall_suppressed = match s.suppression.suppression_reason {
        Some(SuppressionReason::StallStop) => s.suppression.suppressed_target_game.as_str(),
        _ => "",
    };
    let orchestration_categories =
        filter_for_orchestration(&with_categories, stall_suppressed, &s.cooldowns, now);

    let fallback_order = compute_fallback_order(&orchestration_categories);
    let strict_priority_games = resolve_priority_game_names(&settings.priority_games, items);
    let list_key = priority_list_key(&settings.priority_games);
    let priority_list_changed = list_key != s.last_priority_list_key;
    let effective_plan = effective_priority_plan(
        s.inventory_ready(),
        items,
        &settings.priority_games,
        s.priority_plan.as_ref(),
    );
    let priority_order = compute_priority_order(
        settings.obey_priority,
        effective_plan.as_ref(),
        &settings.priority_games,
        &fallback_order,
        &strict_priority_games,
    );
    let best_actionable_game = compute_best_actionable_game(
        &priority_order,
        &fallback_order,
        &orchestration_categories,
        settings.obey_priority,
    );

    let at_drop_boundary = is_at_drop_boundary(
        items,
        &s.active_target_game,
        s.sticky_active_drop_id.as_deref(),
    );

    let target_game = visible_target_game(&s.suppression, &s.active_target_game);
    let display_target_game = if !target_game.trim().is_empty() {
        target_game.trim().to_string()
    } else if s.suppression.suppression_reason == Some(SuppressionReason::ManualStop) {
        s.active_target_game.trim().to_string()
    } else {
        String::new()
    };
    let should_clear_suppressed_watching =
        should_force_clear_watching(&s.suppression, s.watching_game());

    let target = compute_target_drops(&TargetDropsInput {
        target_game: &display_target_game,
        inventory_items: items,
        with_categories: &with_categories,
        allow_watching: s.is_linked(),
        watching: s.watching.as_ref(),
        inventory_fetched_at: s.inventory_fetched_at,
        progress_anchor_by_drop_id: Some(&s.progress_anchors),
        watch_started_at: s.watch_started_at,
        sticky_active_drop_id: s.sticky_active_drop_id.as_deref(),
        now,
    });
    let channel_allowlist = build_channel_allowlist(&display_target_game, &with_categories);
    let can_auto_select_target = can_auto_select_game(
        &s.suppression,
        &display_target_game,
        target.can_watch_target,
    );

    Derived {
        orchestration_categories,
        priority_list_key: list_key,
        priority_list_changed,
        priority_order,
        best_actionable_game,
        at_drop_boundary,
        target_game,
        display_target_game,
        should_clear_suppressed_watching,
        target,
        channel_allowlist,
        can_auto_select_target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::watch_engine::{reduce, WatchEngineEvent};
    use serde_json::json;

    #[test]
    fn settings_from_json_follow_the_schema() {
        let s = EngineSettings::from_settings_json(&json!({
            "priorityGames": ["A", 3, "B"], "obeyPriority": true, "autoClaim": "yes",
            "refreshMinMs": 10, "refreshMaxMs": 5_000_000
        }));
        assert_eq!(s.priority_games, vec!["A", "B"]);
        assert!(s.obey_priority && s.auto_claim);
        assert_eq!((s.refresh_min_ms, s.refresh_max_ms), (3_600_000, 5_000_000));
        let s =
            EngineSettings::from_settings_json(&json!({"refreshMinMs": 9e6, "refreshMaxMs": 4e6}));
        assert_eq!((s.refresh_min_ms, s.refresh_max_ms), (4_000_000, 4_000_000));
        assert_eq!(
            EngineSettings::from_settings_json(&json!(null)),
            EngineSettings::default()
        );
    }

    fn item(id: &str, game: &str, earned: i64) -> InventoryItem {
        raw_item(
            json!({"id": id, "game": game, "title": id, "requiredMinutes": 60,
            "earnedMinutes": earned, "status": "progress", "linked": true}),
        )
    }

    fn ready(items: Vec<InventoryItem>, priority: &[&str]) -> EngineState {
        let mut s = EngineState::new(EngineSettings {
            priority_games: priority.iter().map(|g| g.to_string()).collect(),
            ..Default::default()
        });
        s.auth = AuthStatus::Ok;
        s.inventory = InventoryState::Ready { items };
        s
    }

    #[test]
    fn idle_state_derives_nothing() {
        let d = derive(&EngineState::new(EngineSettings::default()), 0);
        assert!(d.orchestration_categories.is_empty());
        assert_eq!(d.best_actionable_game, "");
        assert_eq!(d.display_target_game, "");
        assert!(!d.target.can_watch_target);
        assert!(!d.priority_list_changed);
    }

    #[test]
    fn ranked_game_wins_and_shows_as_target() {
        let mut s = ready(vec![item("a", "A", 10), item("b", "B", 10)], &["B"]);
        let d = derive(&s, 0);
        assert_eq!(d.priority_order, ["B", "A"]);
        assert_eq!(d.best_actionable_game, "B");
        s.active_target_game = "B".into();
        let d = derive(&s, 0);
        assert_eq!(d.target_game, "B");
        assert_eq!(d.display_target_game, "B");
        assert!(d.target.can_watch_target);
        assert!(d.can_auto_select_target);
        assert_eq!(d.channel_allowlist, None); // unrestricted drop: any channel
    }

    #[test]
    fn the_badge_setting_starts_an_unlinked_campaign_that_was_never_watched() {
        let badge = raw_item(
            json!({"id": "b", "game": "B", "title": "b", "requiredMinutes": 60,
            "earnedMinutes": 0, "status": "locked", "linked": false,
            "campaignHasBadgeOrEmote": true, "blockingReasonHints": ["account_not_linked"]}),
        );
        let mut s = ready(vec![badge], &["B"]);
        s.active_target_game = "B".into();
        let d = derive(&s, 0);
        assert_eq!(d.best_actionable_game, "");
        assert!(!d.target.can_watch_target);

        for on in [
            EngineSettings {
                enable_badges_emotes: true,
                ..s.settings.clone()
            },
            EngineSettings {
                allow_unlinked_games: true,
                ..s.settings.clone()
            },
        ] {
            let mut s = ready(s.inventory_items().to_vec(), &["B"]);
            s.settings = on;
            s.active_target_game = "B".into();
            let d = derive(&s, 0);
            assert_eq!(d.best_actionable_game, "B");
            assert!(d.target.can_watch_target && d.can_auto_select_target);
        }
    }

    #[test]
    fn manual_stop_keeps_the_display_target_but_blocks_auto_select() {
        let mut s = ready(vec![item("a", "A", 10)], &[]);
        s.active_target_game = "A".into();
        s.suppression = reduce(
            &s.suppression,
            &WatchEngineEvent::WatchStop {
                active_target_game: "A".into(),
                at: 1_000,
            },
        );
        let d = derive(&s, 2_000);
        assert_eq!(d.target_game, "");
        assert_eq!(d.display_target_game, "A");
        assert!(!d.can_auto_select_target);
        s.watching = Some(Watching {
            game: "A".into(),
            ..Default::default()
        });
        assert!(derive(&s, 2_000).should_clear_suppressed_watching);
    }

    #[test]
    fn stall_suppression_and_cooldowns_hide_games_from_orchestration() {
        let mut s = ready(vec![item("a", "A", 10), item("b", "B", 10)], &[]);
        s.suppression = reduce(
            &s.suppression,
            &WatchEngineEvent::WatchStallStop {
                active_target_game: "A".into(),
                at: 1_000,
            },
        );
        let d = derive(&s, 2_000);
        assert_eq!(d.best_actionable_game, "B");
        s.suppression = WatchEngineState::default();
        s.cooldowns.insert("B".into(), 10_000);
        assert_eq!(derive(&s, 2_000).best_actionable_game, "A");
        assert_eq!(derive(&s, 20_000).best_actionable_game, "A");
    }

    #[test]
    fn list_edit_is_detected_until_the_key_is_taken_over() {
        let mut s = ready(vec![item("a", "A", 10)], &["A"]);
        s.settings.priority_games = vec!["B".into(), "A".into()];
        assert!(derive(&s, 0).priority_list_changed);
        s.last_priority_list_key = derive(&s, 0).priority_list_key;
        assert!(!derive(&s, 0).priority_list_changed);
    }
}
