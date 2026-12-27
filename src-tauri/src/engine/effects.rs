//! Step 2 of the engine loop: the effects of `useAppModel` and its hooks, run in
//! React's order until the state settles.
//!
//! Each round derives the "render" values once; every effect of the round reads
//! those (like effects of one React commit), mutates the state and queues `Io`.
//! Refs (stall tracker, probe, markers) are read live, as in the hooks.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use serde_json::{json, Value};

use super::channels::{
    allowlist_key, build_channel_diff, compute_auto_switch, is_fresh_cache,
    is_manual_priority_override_active, pick_auto_select_channel, prioritize_channels_by_allowlist,
    should_auto_select_channel, AutoSwitch, ChannelAllowlist, SwitchReason,
    MANUAL_PRIORITY_OVERRIDE_MS,
};
use super::policy::{
    is_game_in_cooldown, rotate_to_next_priority_target, upsert_cooldown, GameCooldownMap,
};
use super::priority::{
    build_live_priority_plan, compute_next_active_target_game, is_game_actionable, NextTargetInput,
};
use super::rules::same_game_name;
use super::stall::{
    decide_channel_fetch_failed, decide_idle_no_farmable, decide_no_progress_recovery,
    decide_watching_no_farmable, ChannelFetchFailedInput, IdleNoFarmableInput, NoProgressInput,
    StallAction, WatchingNoFarmableInput,
};
use super::state::{derive, AutoSwitchInfo, ChannelRef, Derived, EngineState};
use super::watch_engine::{reduce, SuppressionReason, WatchEngineEvent};
use super::watch_session::next_watching_since;
use super::Watching;
use crate::twitch::service::ChannelInfo;

/// Safety net against effect loops (React would warn about a render loop).
pub const MAX_SETTLE_ROUNDS: usize = 8;
/// How long a drop may be overdue before the inventory is checked for it.
const CLAIM_PROBE_OVERDUE_MINUTES: f64 = 1.0;
pub const CLAIM_PROBE_INTERVAL_MS: i64 = 5 * 60_000;
/// Channel cache window: 10 min with the live tracker, 5 min when polling.
pub const TRACKER_REFRESH_WINDOW_MS: i64 = 10 * 60_000;
/// Pause after the first failed channel fetch; it doubles with each failure in a row.
pub const CHANNEL_RETRY_BASE_MS: i64 = 15_000;
pub const CHANNEL_RETRY_MAX_MS: i64 = 5 * 60_000;

/// How long to wait after `failures` failed channel fetches in a row (15 s, 30 s, … 5 min).
pub fn channel_retry_delay(failures: u32) -> i64 {
    let doublings = failures.saturating_sub(1).min(16);
    (CHANNEL_RETRY_BASE_MS << doublings).min(CHANNEL_RETRY_MAX_MS)
}

/// Network work the runtime performs; results come back as inputs.
#[derive(Debug, Clone, PartialEq)]
pub enum Io {
    FetchInventory,
    FetchChannels {
        game: String,
        request_id: u64,
        force: bool,
        /// The channels the target's drops are restricted to: the fetch also asks
        /// for those, as the game's directory only lists its biggest streams.
        allowlist: Option<ChannelAllowlist>,
    },
    ClearTracker,
    WatchPing {
        /// Start a new playback session instead of going on with the current one.
        renew: bool,
        login: String,
        channel_id: String,
        stream_id: Option<String>,
    },
    DropProgress {
        channel_id: String,
    },
    AutoClaim {
        items: Vec<crate::twitch::service::InventoryItem>,
    },
    ClaimFromEvent {
        event: super::claim::DropClaimEvent,
        item: Option<Box<crate::twitch::service::InventoryItem>>,
    },
}

/// Things the app shell reacts to (stats, alerts, logout).
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// Earned drop minutes went up (inventory fetch, PubSub or poll).
    MinutesEarned(f64),
    /// Three good pings: one watched minute for the stats.
    WatchMinute {
        game: String,
    },
    AuthError(String),
    Claim(super::claim::ClaimEvent),
    Alert(super::alerts::Alert),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EngineLog {
    pub message: &'static str,
    pub data: Value,
}

#[derive(Debug, Default)]
pub struct Settled {
    pub io: Vec<Io>,
    pub notices: Vec<Notice>,
    pub logs: Vec<EngineLog>,
    /// Rounds it took; `MAX_SETTLE_ROUNDS` means it did not settle.
    pub rounds: usize,
}

impl Settled {
    pub fn log(&mut self, message: &'static str, data: Value) {
        self.logs.push(EngineLog { message, data });
    }
}

/// Hash of everything effects can change, to detect a settled state.
fn fingerprint(s: &EngineState) -> u64 {
    let mut h = DefaultHasher::new();
    format!(
        "{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}",
        s.watching,
        s.watch_started_at,
        s.suppression,
        s.cooldowns,
        s.auto_select_enabled,
        s.priority_plan,
        s.channels,
        s.active_target_game,
        s.last_priority_list_key,
        s.stall_tracker,
        s.confirmation_probe,
        s.no_farmable,
        s.sticky_active_drop_id,
        (s.inventory_fetch_queued, s.inventory_fetch_in_flight),
        s.watching_since,
        s.claim_probe_last_at,
        s.timers,
    )
    .hash(&mut h);
    h.finish()
}

// --- state setters shared by effects and commands --------------------------------

/// `setWatchingFromChannel` + `useWatchSessionMeta` + `useWatchingSince`.
pub fn set_watching_from_channel(s: &mut EngineState, channel: &ChannelInfo, now: i64) {
    let next = Watching {
        id: channel.id.clone(),
        name: channel.display_name.clone(),
        game: channel.game.clone(),
        login: Some(channel.login.clone()),
        channel_id: Some(channel.id.clone()),
        stream_id: channel.stream_id.clone(),
    };
    if s.watching.as_ref() == Some(&next) {
        return;
    }
    let session_key = |w: &Watching| format!("{}:{}", w.id, w.stream_id.as_deref().unwrap_or(""));
    if s.watching.as_ref().map(session_key) != Some(session_key(&next)) {
        s.watch_started_at = Some(now);
    }
    s.last_watched = Some((channel.id.clone(), channel.login.trim().to_lowercase()));
    s.watching = Some(next);
    s.watching_since = next_watching_since(true, s.watching_since, now);
}

pub fn clear_watching(s: &mut EngineState, now: i64) {
    if s.watching.is_none() {
        return;
    }
    s.watching = None;
    s.watch_started_at = None;
    s.watching_since = next_watching_since(false, s.watching_since, now);
}

fn set_cooldown(s: &mut EngineState, game: &str, duration_ms: i64, now: i64) {
    upsert_cooldown(&mut s.cooldowns, game, now + duration_ms);
}

fn next_target_game(
    cooldowns: &GameCooldownMap,
    allow_unlinked: bool,
    d: &Derived,
    current: &str,
    now: i64,
) -> String {
    rotate_to_next_priority_target(
        &d.priority_order,
        current,
        |g| is_game_in_cooldown(cooldowns, g, now),
        |g| is_game_actionable(g, &d.orchestration_categories, allow_unlinked),
    )
}

// --- settle -------------------------------------------------------------------

/// Runs effect rounds until nothing changes. `now` is fixed for the whole settle.
pub fn settle(s: &mut EngineState, now: i64) -> Settled {
    let progress_at = |s: &EngineState| {
        s.stall_tracker
            .as_ref()
            .map(|t| (t.key.clone(), t.last_progress_at))
    };
    let progress_before = progress_at(s);
    let mut out = run_rounds(s, now);
    log_watching(s, &mut out);
    if let (Some((key, before)), Some((next_key, after))) = (progress_before, progress_at(s)) {
        if key == next_key && after - before >= PROGRESS_GAP_LOG_MS {
            let gap = (after - before) / 1000;
            out.log("watch: minutes count again", json!({"gapSeconds": gap}));
        }
    }
    out
}

/// Minutes normally count every 60 s; a longer gap than this is worth a log line.
const PROGRESS_GAP_LOG_MS: i64 = 3 * 60_000;

/// Logs every change of the watched channel, whoever caused it.
fn log_watching(s: &mut EngineState, out: &mut Settled) {
    let current = s.watching.as_ref().map(|w| w.id.clone());
    if current == s.logged_watching_id {
        return;
    }
    let channel = s.watching.as_ref().map(|w| w.name.clone());
    let game = s.watching.as_ref().map(|w| w.game.clone());
    s.logged_watching_id = current;
    out.log("watch: channel", json!({"channel": channel, "game": game}));
}

fn run_rounds(s: &mut EngineState, now: i64) -> Settled {
    let mut out = Settled::default();
    for round in 1..=MAX_SETTLE_ROUNDS {
        out.rounds = round;
        let before = fingerprint(s);
        let d = derive(s, now);
        run_effects(s, &d, now, &mut out);
        if fingerprint(s) == before {
            return out;
        }
    }
    out.log(
        "engine: settle did not converge",
        json!({"rounds": MAX_SETTLE_ROUNDS}),
    );
    out
}

fn run_effects(s: &mut EngineState, d: &Derived, now: i64, out: &mut Settled) {
    // Values as rendered this round (React effects of one commit all see these).
    let watching = s.watching.clone();
    let active_target = s.active_target_game.clone();
    let auto_select_enabled = s.auto_select_enabled;

    priority_effects(s, d, watching.as_ref(), &active_target, now);
    suppression_sync(s, d, watching.as_ref(), now);
    s.sticky_active_drop_id = d.target.active_drop_info.as_ref().map(|a| a.id.clone());
    channel_effects(s, d, watching.as_ref(), auto_select_enabled, now, out);
    autopilot_effects(s, d, watching.as_ref(), auto_select_enabled, now, out);
    claim_probe(s, d, watching.as_ref(), now, out);
    stall_effects(
        s,
        d,
        watching.as_ref(),
        &active_target,
        auto_select_enabled,
        now,
        out,
    );
    super::timers::timer_effects(s, watching.as_ref(), now, out);
}

/// `usePriorityOrchestration` effects.
fn priority_effects(
    s: &mut EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    active_target: &str,
    now: i64,
) {
    let ready = s.inventory_ready();
    if matches!(s.inventory, super::inventory::InventoryState::Idle) {
        s.priority_plan = None;
        s.active_target_game.clear();
    }
    if ready {
        s.priority_plan = Some(build_live_priority_plan(
            s.inventory_items(),
            &s.settings.priority_games,
        ));
        if d.best_actionable_game.is_empty() && watching.is_some() {
            clear_watching(s, now);
        }
    }
    let next = compute_next_active_target_game(&NextTargetInput {
        inventory_ready: ready,
        active_target_game: active_target,
        best_actionable_game: &d.best_actionable_game,
        obey_priority: s.settings.obey_priority,
        with_categories: &d.orchestration_categories,
        watching_game: watching.map_or("", |w| w.game.as_str()),
        allow_upcoming: s.settings.allow_unlinked_games,
        allow_strict_preemption_while_watching: s.settings.obey_priority && d.priority_list_changed,
        allow_priority_list_preemption: d.priority_list_changed,
        priority_games: &s.settings.priority_games,
        at_drop_boundary: d.at_drop_boundary,
    });
    if next != active_target {
        s.active_target_game = next;
    }
    s.last_priority_list_key = d.priority_list_key.clone();
}

/// `useWatchSuppressionSync`: safety clear, else a `sync` (also on hold expiry,
/// which the runtime wakes up for).
fn suppression_sync(s: &mut EngineState, d: &Derived, watching: Option<&Watching>, now: i64) {
    if d.should_clear_suppressed_watching {
        clear_watching(s, now);
        return;
    }
    s.suppression = reduce(
        &s.suppression,
        &WatchEngineEvent::Sync {
            watching_game: watching.map_or("", |w| w.game.as_str()).trim().to_string(),
            now,
        },
    );
}

pub fn should_track_channels(
    s: &EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    auto_select_enabled: bool,
) -> bool {
    let has_trackable_target =
        !d.display_target_game.is_empty() && (d.target.can_watch_target || watching.is_some());
    s.is_linked()
        && has_trackable_target
        && (s.channel_picker_open
            || auto_select_enabled
            || watching.is_some()
            || s.settings.auto_switch)
}

/// `fetchChannels`: queues a fetch unless one is in flight, the cache is fresh, or
/// the last fetch failed and its retry pause is not over. `allowlist` is the
/// target's channel restriction (`Derived::channel_allowlist`).
pub fn fetch_channels(
    s: &mut EngineState,
    game: &str,
    allowlist: Option<&ChannelAllowlist>,
    force: bool,
    now: i64,
    out: &mut Settled,
) {
    if !s.is_linked() || game.is_empty() || s.channels.in_flight.iter().any(|g| g == game) {
        return;
    }
    let st = &s.channels;
    if !force && st.retry_at.is_some_and(|at| at > now) {
        return;
    }
    if !force
        && is_fresh_cache(
            st.fetched_at,
            &st.game,
            game,
            now,
            TRACKER_REFRESH_WINDOW_MS,
        )
    {
        return;
    }
    let c = &mut s.channels;
    c.request_seq += 1;
    c.in_flight.push(game.to_string());
    if !c.channels.is_empty() && c.game == game {
        c.refreshing = true;
    } else {
        c.loading = true;
    }
    c.error = None;
    out.io.push(Io::FetchChannels {
        game: game.to_string(),
        request_id: c.request_seq,
        force,
        allowlist: allowlist.cloned(),
    });
}

/// `useChannelStore` / `useChannelFetch` effects.
fn channel_effects(
    s: &mut EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    auto_select_enabled: bool,
    now: i64,
    out: &mut Settled,
) {
    let target = d.display_target_game.clone();
    let track = should_track_channels(s, d, watching, auto_select_enabled);
    let c = &mut s.channels;
    if track {
        c.tracker_cleared = false;
    } else {
        // resetAll + stop the tracker once.
        c.channels.clear();
        c.diff = None;
        c.error = None;
        c.fetched_at = None;
        c.game.clear();
        c.loading = false;
        c.refreshing = false;
        c.auto_switch = None;
        c.failures = 0;
        c.retry_at = None;
        c.permanent_failures = 0;
        if !c.tracker_cleared {
            c.tracker_cleared = true;
            out.io.push(Io::ClearTracker);
        }
    }
    if s.is_linked() && !target.is_empty() && track {
        let c = &mut s.channels;
        if !c.last_tracked_game.is_empty() && c.last_tracked_game != target {
            out.io.push(Io::ClearTracker);
            c.channels.clear();
            c.diff = None;
            c.error = None;
            c.fetched_at = None;
            c.game.clear();
            c.failures = 0;
            c.retry_at = None;
            c.permanent_failures = 0;
        }
        c.last_tracked_game = target.clone();
    }
    // Keep allowlisted channels first; a changed allowlist forces a refetch.
    let allowlist = d.channel_allowlist.as_ref();
    let prioritized = prioritize_channels_by_allowlist(&s.channels.channels, allowlist);
    let same_ids = prioritized.len() == s.channels.channels.len()
        && prioritized
            .iter()
            .zip(&s.channels.channels)
            .all(|(a, b)| a.id == b.id);
    if !same_ids {
        if let Some(diff) = build_channel_diff(&s.channels.channels, &prioritized, now) {
            s.channels.diff = Some(diff);
        }
        s.channels.channels = prioritized;
    }
    let key = allowlist_key(allowlist);
    if s.channels.allowlist_key != key {
        out.log(
            "channels: allowlist changed",
            json!({"game": target, "previousKey": s.channels.allowlist_key, "nextKey": key}),
        );
        s.channels.allowlist_key = key;
        if track && !target.is_empty() && s.is_linked() {
            fetch_channels(s, &target, allowlist, true, now, out);
        }
    }
    // Fetch when needed (respects the cache; the runtime wakes at cache expiry).
    if track && !target.is_empty() {
        fetch_channels(s, &target, allowlist, false, now, out);
    }
}

/// `useChannelAutopilot`: auto-select a first channel, auto-switch or clear.
fn autopilot_effects(
    s: &mut EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    auto_select_enabled: bool,
    now: i64,
    out: &mut Settled,
) {
    let allowlist = d.channel_allowlist.as_ref();
    let channels = s.channels.channels.clone();
    let can_watch = d.can_auto_select_target;
    if should_auto_select_channel(
        s.is_linked(),
        auto_select_enabled,
        can_watch,
        &channels,
        watching,
        allowlist,
    ) {
        if let Some(first) = pick_auto_select_channel(&channels, allowlist) {
            set_watching_from_channel(s, first, now);
        }
    }
    let manual_override_active = is_manual_priority_override_active(
        s.manual_override.as_ref(),
        &d.display_target_game,
        now,
        MANUAL_PRIORITY_OVERRIDE_MS,
    );
    let force = (s.settings.obey_priority || d.priority_list_changed) && !manual_override_active;
    match compute_auto_switch(
        s.is_linked(),
        watching,
        &channels,
        s.settings.auto_switch,
        force,
        can_watch,
        allowlist,
    ) {
        AutoSwitch::None => {}
        AutoSwitch::Clear => clear_watching(s, now),
        AutoSwitch::Switch { reason, next } => {
            let Some(w) = watching else { return };
            set_watching_from_channel(s, &next, now);
            s.channels.auto_switch = Some(AutoSwitchInfo {
                at: now,
                reason,
                from: Some(ChannelRef {
                    id: w.id.clone(),
                    name: w.name.clone(),
                }),
                to: ChannelRef {
                    id: next.id.clone(),
                    name: next.display_name.clone(),
                },
            });
            out.log(
                "channels: auto-switch",
                json!({"reason": reason, "to": next.id}),
            );
        }
    }
}

/// Twitch reports a finished drop by itself (`drop-claim` event). This only checks
/// the inventory when a drop should be done and that report did not come.
fn claim_probe(
    s: &mut EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    now: i64,
    out: &mut Settled,
) {
    let (Some(_), Some(info)) = (watching, d.target.active_drop_info.as_ref()) else {
        return;
    };
    let anchor = info.progress_anchor_at.or(s.inventory_fetched_at);
    let remaining_base = (info.required_minutes - info.earned_minutes).max(0.0);
    let elapsed = anchor.map_or(0.0, |a| ((now - a) as f64 / 60_000.0).max(0.0));
    if elapsed - remaining_base < CLAIM_PROBE_OVERDUE_MINUTES {
        return;
    }
    if s.inventory_fetch_in_flight
        || inventory_backing_off(s)
        || now - s.claim_probe_last_at < CLAIM_PROBE_INTERVAL_MS
    {
        return;
    }
    s.claim_probe_last_at = now;
    request_inventory_fetch(s, out);
}

/// After a failed inventory fetch the engine's own probes (claim probe, stall
/// confirmation, PubSub reconcile) wait for the retry that `inventory_fetched`
/// schedules with a growing pause. They would only repeat the same heavy request
/// set while Twitch fails or limits the rate. A refresh the user asks for still runs.
pub fn inventory_backing_off(s: &EngineState) -> bool {
    s.inventory_failures > 0
}

/// `fetchInventory`: one fetch at a time, a request during a fetch is queued.
pub fn request_inventory_fetch(s: &mut EngineState, out: &mut Settled) {
    if s.inventory_fetch_in_flight {
        s.inventory_fetch_queued = true;
        return;
    }
    s.inventory_fetch_in_flight = true;
    out.io.push(Io::FetchInventory);
}

/// `useStallRecovery`: retarget after a stall-stop, then the stall evaluation.
fn stall_effects(
    s: &mut EngineState,
    d: &Derived,
    watching: Option<&Watching>,
    active_target: &str,
    auto_select_enabled: bool,
    now: i64,
    out: &mut Settled,
) {
    if s.suppression.suppression_reason == Some(SuppressionReason::StallStop) {
        let suppressed = s.suppression.suppressed_target_game.clone();
        if !suppressed.is_empty() && active_target == suppressed {
            let next = next_target_game(
                &s.cooldowns,
                s.settings.allow_unlinked_games,
                d,
                &suppressed,
                now,
            );
            if !next.is_empty() {
                out.log(
                    "watch-engine: retarget",
                    json!({"reason": "stall-stop", "from": suppressed, "to": next}),
                );
                s.auto_select_enabled = true;
                s.active_target_game = next;
            }
        }
    }

    let allowlist = d.channel_allowlist.as_ref();
    // The stall decisions read the cooldowns as rendered this round.
    let cooldowns = s.cooldowns.clone();
    let allow_unlinked = s.settings.allow_unlinked_games;
    let next_target = |game: &str| next_target_game(&cooldowns, allow_unlinked, d, game, now);
    let actions = match watching {
        None => {
            s.stall_tracker = None;
            s.confirmation_probe = None;
            let give_up = decide_channel_fetch_failed(&ChannelFetchFailedInput {
                allow_watching: s.is_linked(),
                auto_select_enabled,
                target_game: &d.target_game,
                active_target_game: active_target,
                failures: s.channels.permanent_failures,
                has_channels: !s.channels.channels.is_empty()
                    && same_game_name(&s.channels.game, &d.target_game),
                next_target_game: &next_target,
            });
            if !give_up.is_empty() {
                s.no_farmable = None;
                run_stall_actions(s, give_up, allowlist, now, out);
                return;
            }
            let decision = decide_idle_no_farmable(&IdleNoFarmableInput {
                allow_watching: s.is_linked(),
                auto_select_enabled,
                target_game: &d.target_game,
                active_target_game: active_target,
                channel_allowlist: d.channel_allowlist.as_ref(),
                channels: &s.channels.channels,
                channels_game: &s.channels.game,
                channels_loading: s.channels.loading,
                channels_refreshing: s.channels.refreshing,
                channels_fetched_at: s.channels.fetched_at,
                no_farmable: s.no_farmable.as_ref(),
                next_target_game: &next_target,
                is_game_actionable: &|g| {
                    is_game_actionable(g, &d.orchestration_categories, allow_unlinked)
                },
                now,
            });
            s.no_farmable = decision.no_farmable;
            decision.actions
        }
        Some(w) if d.target.active_drop_info.is_none() && !d.target_game.is_empty() => {
            let decision = decide_watching_no_farmable(&WatchingNoFarmableInput {
                watching: w,
                target_game: &d.target_game,
                active_target_game: active_target,
                channel_allowlist: d.channel_allowlist.as_ref(),
                channels: &s.channels.channels,
                channels_loading: s.channels.loading,
                target_drops: &d.target.target_drops,
                no_farmable: s.no_farmable.as_ref(),
                now,
                next_target_game: &next_target,
            });
            s.no_farmable = decision.no_farmable;
            if decision.reset_stall_tracking {
                s.stall_tracker = None;
                s.confirmation_probe = None;
            }
            decision.actions
        }
        Some(w) => {
            s.no_farmable = None;
            let Some(info) = d.target.active_drop_info.as_ref() else {
                s.stall_tracker = None;
                s.confirmation_probe = None;
                return;
            };
            let decision = decide_no_progress_recovery(&NoProgressInput {
                watching: w,
                active_drop: info,
                target_game: &d.target_game,
                active_target_game: active_target,
                channels: &s.channels.channels,
                last_watch_ok: s.watch_stats.last_ok,
                now,
                tracker: s.stall_tracker.as_ref(),
                confirmation_probe: s.confirmation_probe.as_ref(),
                next_target_game: &next_target,
            });
            s.stall_tracker = decision.tracker;
            s.confirmation_probe = decision.confirmation_probe;
            decision.actions
        }
    };
    run_stall_actions(s, actions, allowlist, now, out);
}

/// `allowlist`: the target's channel restriction, for a channel refresh.
fn run_stall_actions(
    s: &mut EngineState,
    actions: Vec<StallAction>,
    allowlist: Option<&ChannelAllowlist>,
    now: i64,
    out: &mut Settled,
) {
    for action in actions {
        match action {
            StallAction::Log { message, data } => out.log(message, data),
            StallAction::SwitchChannel(c) => {
                let from = s.watching.as_ref().map(|w| ChannelRef {
                    id: w.id.clone(),
                    name: w.name.clone(),
                });
                set_watching_from_channel(s, &c, now);
                // Told like an auto-switch, so the history shows recovery moves too.
                if from.as_ref().is_some_and(|f| f.id != c.id) {
                    s.channels.auto_switch = Some(AutoSwitchInfo {
                        at: now,
                        reason: SwitchReason::Recovery,
                        from,
                        to: ChannelRef {
                            id: c.id.clone(),
                            name: c.display_name.clone(),
                        },
                    });
                }
            }
            StallAction::SetCooldown {
                game, duration_ms, ..
            } => set_cooldown(s, &game, duration_ms, now),
            StallAction::Retarget(to) => s.active_target_game = to,
            StallAction::EnableAutoSelect => s.auto_select_enabled = true,
            StallAction::StopWatching => clear_watching(s, now),
            StallAction::DispatchStallStop { game, .. } => {
                s.suppression = reduce(
                    &s.suppression,
                    &WatchEngineEvent::WatchStallStop {
                        active_target_game: game,
                        at: now,
                    },
                );
            }
            StallAction::RefreshChannels(game) => {
                fetch_channels(s, &game, allowlist, true, now, out)
            }
            // The claim probe may have asked in this very round.
            StallAction::RefreshInventory => {
                if !s.inventory_fetch_in_flight && !inventory_backing_off(s) {
                    request_inventory_fetch(s, out)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::inventory::InventoryState;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::state::{AuthStatus, EngineSettings};
    use crate::twitch::errors::TwitchError;
    use crate::twitch::service::InventoryItem;

    fn item(id: &str, game: &str, earned: i64) -> InventoryItem {
        raw_item(
            json!({"id": id, "game": game, "title": id, "requiredMinutes": 60,
            "earnedMinutes": earned, "status": "progress", "linked": true, "campaignId": format!("c-{id}")}),
        )
    }

    fn channel(id: &str, game: &str) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            login: id.into(),
            display_name: id.to_uppercase(),
            game: game.into(),
            viewers: 10,
            ..Default::default()
        }
    }

    #[test]
    fn a_recovery_channel_switch_is_told_like_an_auto_switch() {
        let mut s = EngineState::new(EngineSettings::default());
        let switch = |s: &mut EngineState, c: &ChannelInfo, now: i64| {
            let action = StallAction::SwitchChannel(Box::new(c.clone()));
            run_stall_actions(s, vec![action], None, now, &mut Settled::default());
        };
        // Not watching before: a start, not a switch.
        switch(&mut s, &channel("a", "G"), 1);
        assert_eq!(s.channels.auto_switch, None);
        switch(&mut s, &channel("b", "G"), 2);
        let info = s.channels.auto_switch.clone().expect("switch is told");
        assert_eq!((info.at, info.reason), (2, SwitchReason::Recovery));
        assert_eq!(info.from.map(|f| f.name), Some("A".to_string()));
        assert_eq!(info.to.name, "B");
    }

    fn engine(items: Vec<InventoryItem>, priority: &[&str]) -> EngineState {
        let mut s = EngineState::new(EngineSettings {
            priority_games: priority.iter().map(|g| g.to_string()).collect(),
            ..Default::default()
        });
        s.auth = AuthStatus::Ok;
        s.inventory = InventoryState::Ready { items };
        s.inventory_fetched_at = Some(0);
        s
    }

    #[test]
    fn logs_the_watched_channel_and_gaps_in_the_credit() {
        let mut s = engine(vec![item("a", "Game", 10)], &["Game"]);
        let logs = |out: &Settled| -> Vec<String> {
            out.logs
                .iter()
                .filter(|l| l.message.starts_with("watch: "))
                .map(|l| format!("{} {}", l.message, l.data))
                .collect()
        };
        // The channels arrive and the engine picks one itself.
        let first = settle(&mut s, 0);
        assert!(logs(&first).is_empty());
        deliver_channels(&mut s, &first, vec![channel("x", "Game")], 0);
        assert_eq!(
            logs(&settle(&mut s, 0)),
            [r#"watch: channel {"channel":"X","game":"Game"}"#]
        );
        assert!(logs(&settle(&mut s, 1_000)).is_empty());
        for (earned, now, expected) in [
            (11, 60_000, vec![]),
            (
                12,
                360_000,
                vec![r#"watch: minutes count again {"gapSeconds":300}"#],
            ),
        ] {
            s.inventory = InventoryState::Ready {
                items: vec![item("a", "Game", earned)],
            };
            assert_eq!(logs(&settle(&mut s, now)), expected);
        }
        clear_watching(&mut s, 400_000);
        s.auto_select_enabled = false;
        assert_eq!(
            logs(&settle(&mut s, 400_000)),
            [r#"watch: channel {"channel":null,"game":null}"#]
        );
    }

    /// Simulates the channel fetch for `game` coming back with `list`.
    fn deliver_channels(s: &mut EngineState, out: &Settled, list: Vec<ChannelInfo>, now: i64) {
        for io in &out.io {
            if let Io::FetchChannels {
                game, request_id, ..
            } = io
            {
                apply_channels_for_test(s, game, *request_id, list.clone(), now);
            }
        }
    }

    fn apply_channels_for_test(
        s: &mut EngineState,
        game: &str,
        request_id: u64,
        list: Vec<ChannelInfo>,
        now: i64,
    ) {
        let c = &mut s.channels;
        c.in_flight.retain(|g| g != game);
        c.latest_applied_request = request_id;
        c.diff = build_channel_diff(&c.channels, &list, now);
        c.channels = list;
        c.fetched_at = Some(now);
        c.game = game.to_string();
        c.loading = false;
        c.refreshing = false;
    }

    #[test]
    fn picks_the_ranked_target_and_fetches_its_channels() {
        let mut s = engine(vec![item("a", "A", 10), item("b", "B", 10)], &["B"]);
        let out = settle(&mut s, 1_000);
        assert!(out.rounds < MAX_SETTLE_ROUNDS);
        assert_eq!(s.active_target_game, "B");
        assert!(out
            .io
            .iter()
            .any(|io| matches!(io, Io::FetchChannels { game, .. } if game == "B")));
        assert!(s.channels.loading);
        assert!(s.watching.is_none());
    }

    #[test]
    fn auto_selects_a_channel_once_the_list_arrives() {
        let mut s = engine(vec![item("a", "A", 10)], &[]);
        let out = settle(&mut s, 1_000);
        deliver_channels(
            &mut s,
            &out,
            vec![channel("x", "A"), channel("y", "A")],
            2_000,
        );
        let out = settle(&mut s, 2_000);
        assert!(out.rounds < MAX_SETTLE_ROUNDS);
        let w = s.watching.as_ref().expect("watching");
        assert_eq!(w.id, "x");
        assert_eq!(s.watch_started_at, Some(2_000));
        assert_eq!(s.watching_since.since, Some(2_000));
        // settling again changes nothing
        let again = settle(&mut s, 2_500);
        assert!(again
            .io
            .iter()
            .all(|io| !matches!(io, Io::FetchChannels { .. })));
        assert_eq!(s.watching.as_ref().unwrap().id, "x");
    }

    #[test]
    fn manual_stop_holds_then_releases() {
        let mut s = engine(vec![item("a", "A", 10)], &[]);
        let out = settle(&mut s, 1_000);
        deliver_channels(&mut s, &out, vec![channel("x", "A")], 1_000);
        settle(&mut s, 1_000);
        assert!(s.watching.is_some());
        // user stops: clear watching + watch/stop
        clear_watching(&mut s, 2_000);
        s.suppression = reduce(
            &s.suppression,
            &WatchEngineEvent::WatchStop {
                active_target_game: s.active_target_game.clone(),
                at: 2_000,
            },
        );
        settle(&mut s, 2_000);
        assert!(s.watching.is_none(), "suppressed game is not re-picked");
        settle(&mut s, 60_000);
        assert!(s.watching.is_none(), "still inside the 2 min hold");
        settle(&mut s, 2_000 + 120_000);
        assert_eq!(s.watching.as_ref().map(|w| w.id.as_str()), Some("x"));
    }

    #[test]
    fn stalled_game_is_left_for_the_next_one() {
        let mut s = engine(vec![item("a", "A", 10), item("b", "B", 10)], &["A", "B"]);
        let out = settle(&mut s, 0);
        deliver_channels(&mut s, &out, vec![channel("x", "A")], 0);
        settle(&mut s, 0);
        assert_eq!(s.watching.as_ref().unwrap().id, "x");
        // no progress for a long time and no other channel: refresh, then give up
        let mut t = 0;
        for _ in 0..12 {
            t += 5 * 60_000;
            let out = settle(&mut s, t);
            for io in &out.io {
                if let Io::FetchChannels {
                    game, request_id, ..
                } = io
                {
                    let list = if game == "A" {
                        vec![channel("x", "A")]
                    } else {
                        vec![channel("y", "B")]
                    };
                    apply_channels_for_test(&mut s, game, *request_id, list, t);
                }
                if let Io::FetchInventory = io {
                    s.inventory_fetch_in_flight = false;
                }
            }
            if s.active_target_game == "B" {
                break;
            }
        }
        assert_eq!(s.active_target_game, "B");
        assert!(is_game_in_cooldown(&s.cooldowns, "A", t));
        settle(&mut s, t);
        assert_eq!(s.watching.as_ref().map(|w| w.game.as_str()), Some("B"));
    }

    /// Ranked [A, B]: A is on a cooldown and the engine farms B. When A can be
    /// farmed again it takes over, but only once the drop of B is done.
    #[test]
    fn a_higher_ranked_game_returns_after_the_current_drop() {
        const MINUTE: i64 = 60_000;
        let items = vec![item("a", "A", 10), item("b1", "B", 10), item("b2", "B", 0)];
        let mut s = engine(items.clone(), &["A", "B"]);
        set_cooldown(&mut s, "A", 10 * MINUTE, 0);
        let step = |s: &mut EngineState, now: i64| {
            let out = settle(s, now);
            for io in &out.io {
                if let Io::FetchChannels {
                    game, request_id, ..
                } = io
                {
                    let id = if game == "A" { "x" } else { "y" };
                    apply_channels_for_test(s, game, *request_id, vec![channel(id, game)], now);
                }
            }
            settle(s, now);
        };
        let watched = |s: &EngineState| s.watching.as_ref().map(|w| w.game.clone());
        step(&mut s, 0);
        assert_eq!(s.active_target_game, "B");
        assert_eq!(watched(&s).as_deref(), Some("B"));

        // The cooldown of A is over in the middle of the drop: B goes on.
        step(&mut s, 11 * MINUTE);
        assert!(!is_game_in_cooldown(&s.cooldowns, "A", 11 * MINUTE));
        assert_eq!(s.active_target_game, "B");
        assert_eq!(watched(&s).as_deref(), Some("B"));

        // The drop of B is fully watched: A takes over, although B has more drops.
        let mut done = items;
        done[1].earned_minutes = 60.0;
        s.inventory = InventoryState::Ready { items: done };
        step(&mut s, 12 * MINUTE);
        assert_eq!(s.active_target_game, "A");
        step(&mut s, 12 * MINUTE + 1);
        assert_eq!(watched(&s).as_deref(), Some("A"));
        step(&mut s, 13 * MINUTE);
        assert_eq!(s.active_target_game, "A");
    }

    /// A campaign restricted to channels that are not among the game's biggest
    /// streams: the fetch is told which channels to ask for, and the allowed
    /// channel it brings back is watched instead of the game being skipped.
    #[test]
    fn a_restricted_campaign_asks_for_its_channels_and_watches_the_allowed_one() {
        let mut restricted = item("a", "A", 10);
        restricted.allowed_channel_ids = Some(vec!["7".to_string()].into());
        restricted.allowed_channel_logins = Some(vec!["small".to_string()].into());
        let mut s = engine(vec![restricted, item("b", "B", 10)], &["A", "B"]);
        let out = settle(&mut s, 0);
        let asked = out.io.iter().find_map(|io| match io {
            Io::FetchChannels {
                game, allowlist, ..
            } if game == "A" => allowlist.clone(),
            _ => None,
        });
        let asked = asked.expect("the fetch knows the allowed channels");
        assert_eq!(
            (asked.ids, asked.logins),
            (vec!["7".to_string()], vec!["small".to_string()])
        );

        // The directory's big streams plus the allowed channel the lookup found.
        let mut small = channel("7", "A");
        small.login = "small".into();
        small.viewers = 3;
        let list = vec![channel("big", "A"), channel("bigger", "A"), small];
        let mut applied = Settled::default();
        for io in &out.io {
            if let Io::FetchChannels {
                game, request_id, ..
            } = io
            {
                let result = Ok(list.clone());
                crate::engine::inputs::channels_fetched(
                    &mut s,
                    game,
                    *request_id,
                    result,
                    0,
                    &mut applied,
                );
            }
        }
        assert_eq!(
            s.channels.channels[0].id, "7",
            "the allowed channel comes first"
        );
        settle(&mut s, 0);
        assert_eq!(s.watching.as_ref().map(|w| w.id.as_str()), Some("7"));
        assert_eq!(s.active_target_game, "A");
        assert!(!is_game_in_cooldown(&s.cooldowns, "A", 0));

        // An unrestricted target sends no list of channels to ask for.
        let mut s = engine(vec![item("b", "B", 10)], &[]);
        let out = settle(&mut s, 0);
        assert!(out.io.iter().any(
            |io| matches!(io, Io::FetchChannels { game, allowlist: None, .. } if game == "B")
        ));
    }

    #[test]
    fn an_overdue_drop_is_looked_up_once() {
        let start = 1_000_000_000;
        let mut s = engine(vec![item("a", "A", 58)], &["A"]);
        s.inventory_fetched_at = Some(start);
        let out = settle(&mut s, start);
        deliver_channels(&mut s, &out, vec![channel("x", "A")], start);
        let mut fetches = Vec::new();
        for t in (0..10 * 60_000).step_by(15_000) {
            let out = settle(&mut s, start + t);
            if out.io.iter().any(|io| matches!(io, Io::FetchInventory)) {
                fetches.push(t / 1000);
                s.inventory_fetch_in_flight = false;
            }
        }
        // 2 minutes to go and 1 minute of patience; then stall recovery takes over
        assert_eq!(fetches, [180]);
        assert!(!s.inventory_fetch_queued);
    }

    #[test]
    fn idle_inventory_resets_the_target() {
        let mut s = engine(vec![item("a", "A", 10)], &[]);
        settle(&mut s, 0);
        assert_eq!(s.active_target_game, "A");
        s.inventory = InventoryState::Idle;
        settle(&mut s, 1);
        assert_eq!(s.active_target_game, "");
        assert!(s.priority_plan.is_none());
    }

    fn offline() -> Option<TwitchError> {
        Some(TwitchError::Other("no network".into()))
    }

    fn no_slug() -> Option<TwitchError> {
        Some(TwitchError::service(
            crate::twitch::errors::codes::GAME_SLUG_MISSING,
            "no slug",
        ))
    }

    /// Answers every channel fetch in `out`: `fail(game)` gives the error, if any.
    /// Returns how many failed.
    fn answer_channels(
        s: &mut EngineState,
        out: &Settled,
        now: i64,
        fail: impl Fn(&str) -> Option<TwitchError>,
    ) -> usize {
        let mut n = 0;
        for io in &out.io {
            if let Io::FetchChannels {
                game, request_id, ..
            } = io
            {
                let result = match fail(game) {
                    Some(err) => {
                        n += 1;
                        Err(err)
                    }
                    None => Ok(vec![channel("y", game)]),
                };
                let mut sink = Settled::default();
                crate::engine::inputs::channels_fetched(
                    s,
                    game,
                    *request_id,
                    result,
                    now,
                    &mut sink,
                );
            }
        }
        n
    }

    #[test]
    fn a_failed_channel_fetch_waits_before_the_next_try() {
        use crate::engine::timers::next_wake;
        let mut s = engine(vec![item("a", "A", 10)], &["A"]);
        let out = settle(&mut s, 0);
        assert_eq!(answer_channels(&mut s, &out, 0, |_| offline()), 1);
        assert_eq!(s.channels.retry_at, Some(15_000));
        // the settles right after the error send nothing
        for t in [0, 1_000, 14_999] {
            let out = settle(&mut s, t);
            assert_eq!(answer_channels(&mut s, &out, t, |_| offline()), 0, "at {t}");
        }
        let d = derive(&s, 1_000);
        assert_eq!(next_wake(&s, &d, 1_000), Some(15_000));
        // the pause doubles with each failure in a row
        let out = settle(&mut s, 15_000);
        assert_eq!(answer_channels(&mut s, &out, 15_000, |_| offline()), 1);
        assert_eq!(s.channels.retry_at, Some(45_000));
        // a success ends the pause
        let out = settle(&mut s, 45_000);
        assert_eq!(answer_channels(&mut s, &out, 45_000, |_| None), 0);
        assert_eq!((s.channels.failures, s.channels.retry_at), (0, None));
        assert_eq!(s.channels.channels.len(), 1);
    }

    #[test]
    fn opening_the_channel_picker_ends_the_pause() {
        let mut s = engine(vec![item("a", "A", 10)], &["A"]);
        let out = settle(&mut s, 0);
        answer_channels(&mut s, &out, 0, |_| offline());
        let mut out = Settled::default();
        crate::engine::commands::apply_command(
            &mut s,
            crate::engine::commands::Command::SetChannelPickerOpen(true),
            1_000,
            &mut out,
        );
        let out = settle(&mut s, 1_000);
        assert_eq!(answer_channels(&mut s, &out, 1_000, |_| offline()), 1);
        // the failure count goes on: the next pause is longer
        assert_eq!(s.channels.retry_at, Some(31_000));
    }

    #[test]
    fn an_auth_error_sets_no_pause() {
        let mut s = engine(vec![item("a", "A", 10)], &["A"]);
        let out = settle(&mut s, 0);
        answer_channels(&mut s, &out, 0, |_| Some(TwitchError::unauthorized()));
        assert_eq!((s.channels.failures, s.channels.retry_at), (0, None));
    }

    #[test]
    fn channel_retry_pause_grows_to_five_minutes() {
        let delays: Vec<i64> = (1..=7).map(channel_retry_delay).collect();
        assert_eq!(
            delays,
            [15_000, 30_000, 60_000, 120_000, 240_000, 300_000, 300_000]
        );
        assert_eq!(channel_retry_delay(u32::MAX), CHANNEL_RETRY_MAX_MS);
    }

    #[test]
    fn a_game_without_a_directory_is_left_for_the_next_one() {
        let mut s = engine(vec![item("a", "A", 10), item("b", "B", 10)], &["A", "B"]);
        let mut failed = 0;
        let mut t = 0;
        while s.active_target_game != "B" && t <= 10 * 60_000 {
            let out = settle(&mut s, t);
            failed += answer_channels(&mut s, &out, t, |g| if g == "A" { no_slug() } else { None });
            t += 1_000;
        }
        assert_eq!(s.active_target_game, "B");
        assert_eq!(failed, 3);
        assert!(is_game_in_cooldown(&s.cooldowns, "A", t));
        assert_eq!((s.channels.failures, s.channels.retry_at), (0, None));
        let out = settle(&mut s, t);
        answer_channels(&mut s, &out, t, |_| None);
        settle(&mut s, t);
        assert_eq!(s.watching.as_ref().map(|w| w.game.as_str()), Some("B"));
    }

    #[test]
    fn without_network_the_ranked_game_is_kept() {
        let mut s = engine(
            vec![item("a", "A", 10), item("b", "B", 10), item("c", "C", 10)],
            &["A", "B", "C"],
        );
        let mut failed = 0;
        for t in (0..30 * 60_000).step_by(1_000) {
            let out = settle(&mut s, t);
            failed += answer_channels(&mut s, &out, t, |_| offline());
            assert_eq!(s.active_target_game, "A", "at {t}");
        }
        // 0, 15 s, 45 s, 105 s, 225 s, 465 s, then every 5 minutes up to 30 minutes
        assert_eq!(failed, 10);
        assert!(s.cooldowns.is_empty());
    }

    #[test]
    fn with_no_other_game_the_failing_one_is_kept() {
        let mut s = engine(vec![item("a", "A", 10)], &["A"]);
        let mut failed = 0;
        for t in (0..10 * 60_000).step_by(1_000) {
            let out = settle(&mut s, t);
            failed += answer_channels(&mut s, &out, t, |_| no_slug());
        }
        assert_eq!(s.active_target_game, "A");
        // tries at 0, 15 s, 45 s, 105 s, 225 s, 465 s
        assert_eq!(failed, 6);
    }
}
