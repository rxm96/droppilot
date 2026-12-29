//! Port of `hooks/watch/watchStallRecovery.ts`: detect a watch session that stops
//! earning minutes (or never had a farmable drop) and decide the recovery steps.
//!
//! The decide* functions stay pure: they return `StallAction`s that the
//! orchestration loop executes in order. Log actions carry the same messages and
//! data as the TS version so logs stay comparable.

use std::sync::Arc;

use serde_json::{json, Value};

use super::channels::{ChannelAllowlist, Restriction};
use super::policy::CooldownReason;
use super::rules::{can_earn_drop, same_game_name, Category};
use super::Watching;
use crate::twitch::service::{ChannelInfo, InventoryItem};
use crate::twitch::utils::InventoryStatus;

/// Interval of the watch ping loop (`WATCH_INTERVAL_MS` in `useWatchPing.ts`).
pub const WATCH_INTERVAL_MS: i64 = 20_000;

pub const STALL_NO_PROGRESS_WINDOW_MS: i64 = 15 * 60_000;
pub const STALL_NO_PROGRESS_WINDOW_NEAR_END_MS: i64 = 3 * 60_000;
pub const STALL_RECOVERY_COOLDOWN_MS: i64 = 60_000;
/// After a channel switch, how long the new channel gets before the next recovery
/// step (capped at the active no-progress window).
pub const STALL_CHANNEL_SWITCH_GRACE_MS: i64 = 5 * 60_000;
pub const STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS: u32 = 2;
pub const STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS_NEAR_END: u32 = 1;
pub const STALL_CONFIRMATION_PROBE_COOLDOWN_MS: i64 = 60_000;
pub const NO_FARMABLE_DROP_GRACE_MS: i64 = 30_000;
pub const NO_FARMABLE_GAME_COOLDOWN_MS: i64 = 10 * 60_000;
pub const NO_PROGRESS_GAME_COOLDOWN_MS: i64 = 30 * 60_000;
/// Failed channel fetches in a row after which an idle auto-select moves on to the next game.
pub const CHANNEL_FETCH_MAX_FAILURES: u32 = 3;
/// At or below this predicted remaining time the claim probe runs and the
/// no-progress check uses its tighter near-end window.
pub const CLAIM_PROBE_NEAR_END_MINUTES: f64 = 1.0;

/// Effect descriptors (`StallRecoveryAction` in TS).
#[derive(Debug, Clone, PartialEq)]
pub enum StallAction {
    Log {
        message: &'static str,
        data: Value,
    },
    SwitchChannel(Box<ChannelInfo>),
    SetCooldown {
        game: String,
        duration_ms: i64,
        reason: CooldownReason,
    },
    Retarget(String),
    EnableAutoSelect,
    StopWatching,
    DispatchStallStop {
        game: String,
        context: &'static str,
    },
    RefreshChannels(String),
    RefreshInventory,
}

#[cfg(test)]
impl StallAction {
    /// The TS `kind` string, for tests.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Log { .. } => "log",
            Self::SwitchChannel(_) => "switch-channel",
            Self::SetCooldown { .. } => "set-cooldown",
            Self::Retarget(_) => "retarget",
            Self::EnableAutoSelect => "enable-auto-select",
            Self::StopWatching => "stop-watching",
            Self::DispatchStallStop { .. } => "dispatch-stall-stop",
            Self::RefreshChannels(_) => "refresh-channels",
            Self::RefreshInventory => "refresh-inventory",
        }
    }
}

/// The drop currently being farmed (`target.rs` picks it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActiveDropInfo {
    pub id: String,
    pub title: String,
    pub required_minutes: f64,
    /// What the inventory says, without the minutes watched since.
    pub earned_minutes: f64,
    /// What is left after the minutes watched since `progress_anchor_at`.
    pub remaining_minutes: f64,
    /// From when watched minutes count on top of `earned_minutes`. `None`: the
    /// drop gains nothing live (not watching the target, or an upcoming drop).
    pub progress_anchor_at: Option<i64>,
    pub drop_instance_id: Option<String>,
    pub campaign_id: Option<String>,
    pub allowed_channel_ids: Option<Arc<[String]>>,
    pub allowed_channel_logins: Option<Arc<[String]>>,
}

/// "Watching with no farmable drop" grace-period marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoFarmableMarker {
    pub key: String,
    pub since_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchStallTracker {
    pub key: String,
    pub last_earned_minutes: f64,
    pub last_progress_at: i64,
    pub last_action_at: i64,
    pub recovery_count: u32,
    /// Channels already watched during this stall (never switched back to).
    pub tried_channel_ids: Option<Vec<String>>,
    /// When recovery last switched channels; starts the new channel's grace period.
    pub last_switch_at: Option<i64>,
}

/// Confirmation-probe bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchConfirmationProbe {
    pub key: String,
    pub baseline_progress_at: i64,
    pub last_probe_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StallDecision {
    pub actions: Vec<StallAction>,
    pub no_farmable: Option<NoFarmableMarker>,
}

/// `value || null` for log data.
fn or_null(s: &str) -> Value {
    if s.is_empty() {
        Value::Null
    } else {
        Value::String(s.to_string())
    }
}

/// First non-empty trimmed name (`a.trim() || b.trim() || …`).
fn first_trimmed<'a>(names: &[&'a str]) -> &'a str {
    names
        .iter()
        .map(|n| n.trim())
        .find(|n| !n.is_empty())
        .unwrap_or("")
}

fn first_raw<'a>(names: &[&'a str]) -> &'a str {
    names.iter().copied().find(|n| !n.is_empty()).unwrap_or("")
}

// --- idle (not watching) -------------------------------------------------------

pub struct IdleNoFarmableInput<'a> {
    pub allow_watching: bool,
    pub auto_select_enabled: bool,
    pub target_game: &'a str,
    pub active_target_game: &'a str,
    pub channel_allowlist: Option<&'a ChannelAllowlist>,
    pub channels: &'a [ChannelInfo],
    /// Game the current `channels` snapshot was fetched for (`""` = none yet).
    pub channels_game: &'a str,
    pub channels_loading: bool,
    pub channels_refreshing: bool,
    /// When the current `channels` snapshot arrived.
    pub channels_fetched_at: Option<i64>,
    pub no_farmable: Option<&'a NoFarmableMarker>,
    pub next_target_game: &'a dyn Fn(&str) -> String,
    pub is_game_actionable: &'a dyn Fn(&str) -> bool,
    pub now: i64,
}

/// Idle branch: the target has no channel to watch, so cool the game down and
/// move the target on.
///
/// - Drops restricted to specific channels: none of them is live. Gives up at once.
/// - Unrestricted drops: no live drops channel of the game at all (night, niche
///   game). Gives up only when another game can be farmed, and only when a list
///   fetched again after the first empty one is still empty and
///   `NO_FARMABLE_DROP_GRACE_MS` has passed; with nothing else to farm it waits.
pub fn decide_idle_no_farmable(input: &IdleNoFarmableInput) -> StallDecision {
    let keep = || StallDecision {
        actions: vec![],
        no_farmable: input.no_farmable.cloned(),
    };
    let clear = || StallDecision {
        actions: vec![],
        no_farmable: None,
    };
    if !(input.allow_watching && input.auto_select_enabled && !input.target_game.is_empty()) {
        return clear();
    }
    let restriction = Restriction::from_allowlist(input.channel_allowlist);
    if (input.channels_loading || input.channels_refreshing) && input.channels.is_empty() {
        return keep();
    }
    // No snapshot for this target yet (right after a retarget): wait for it.
    if input.channels_game.trim() != input.target_game.trim() {
        return keep();
    }
    let stalled_game = first_trimmed(&[input.active_target_game, input.target_game]);
    let current = stalled_game;
    let next = if current.is_empty() {
        String::new()
    } else {
        (input.next_target_game)(current)
    };
    if restriction.has_constraints() {
        if input.channels.iter().any(|c| restriction.allows_channel(c)) {
            return clear();
        }
    } else {
        if !input.channels.is_empty() || next.is_empty() || !(input.is_game_actionable)(&next) {
            return clear();
        }
        // One empty list is not enough: mark it, fetch the list again, and give up
        // only if a list fetched after the mark is still empty once the grace is over.
        let confirm = || StallDecision {
            actions: vec![StallAction::RefreshChannels(input.target_game.to_string())],
            no_farmable: Some(NoFarmableMarker {
                key: input.target_game.to_string(),
                since_at: input.now,
            }),
        };
        match input.no_farmable.filter(|m| m.key == input.target_game) {
            None => return confirm(),
            Some(m) if input.now - m.since_at < NO_FARMABLE_DROP_GRACE_MS => return keep(),
            // No list since the mark (or the mark came from the watching branch).
            Some(m) if input.channels_fetched_at.is_none_or(|at| at <= m.since_at) => {
                return confirm()
            }
            Some(_) => {}
        }
    }
    let from_raw = or_null(first_raw(&[input.active_target_game, input.target_game]));
    let mut actions = vec![
        StallAction::SetCooldown {
            game: stalled_game.to_string(),
            duration_ms: NO_FARMABLE_GAME_COOLDOWN_MS,
            reason: CooldownReason::StallNoFarmable,
        },
        StallAction::Log {
            message: "watch-engine: no-farmable idle evaluate",
            data: json!({
                "from": or_null(current),
                "to": or_null(&next),
                "channelsCount": input.channels.len(),
                "allowlistActive": restriction.has_constraints(),
            }),
        },
    ];
    if !next.is_empty() {
        actions.push(StallAction::Log {
            message: "watch-engine: retarget",
            data: json!({"reason": "stall-no-farmable-idle", "from": from_raw, "to": next}),
        });
        actions.push(StallAction::Retarget(next));
    } else {
        actions.push(StallAction::Log {
            message: "watch-engine: retarget skipped",
            data: json!({"reason": "stall-no-farmable-idle-no-next-target", "from": from_raw}),
        });
    }
    actions.push(StallAction::EnableAutoSelect);
    actions.push(StallAction::DispatchStallStop {
        game: first_raw(&[stalled_game, input.active_target_game]).to_string(),
        context: "stall-no-farmable",
    });
    StallDecision {
        actions,
        no_farmable: None,
    }
}

// --- channel fetch keeps failing ------------------------------------------------

pub struct ChannelFetchFailedInput<'a> {
    pub allow_watching: bool,
    pub auto_select_enabled: bool,
    pub target_game: &'a str,
    pub active_target_game: &'a str,
    /// Failed channel fetches in a row for the target that a retry will not fix.
    pub failures: u32,
    /// A channel list for the target is still known (from before the failures).
    pub has_channels: bool,
    pub next_target_game: &'a dyn Fn(&str) -> String,
}

/// Idle branch: the target's channel list failed several times in a row with an
/// error a retry will not fix (a game Twitch has no directory for), and no older
/// list is left. Cool the game down and move on, like a game with no farmable
/// channel. Network and other errors never get here: every game would fail alike,
/// and moving on would only override the user's ranking. Without another game to
/// go to, nothing happens: the fetch keeps retrying with its growing pause.
pub fn decide_channel_fetch_failed(input: &ChannelFetchFailedInput) -> Vec<StallAction> {
    if !(input.allow_watching && input.auto_select_enabled)
        || input.target_game.trim().is_empty()
        || input.failures < CHANNEL_FETCH_MAX_FAILURES
        || input.has_channels
    {
        return vec![];
    }
    let game = first_trimmed(&[input.active_target_game, input.target_game]);
    let next = (input.next_target_game)(game);
    if next.is_empty() {
        return vec![];
    }
    let from_raw = first_raw(&[input.active_target_game, input.target_game]);
    vec![
        StallAction::SetCooldown {
            game: game.to_string(),
            duration_ms: NO_FARMABLE_GAME_COOLDOWN_MS,
            reason: CooldownReason::ChannelFetchFailed,
        },
        StallAction::Log {
            message: "watch-engine: retarget",
            data: json!({"reason": "channel-fetch-failed", "from": from_raw, "to": next,
                "failures": input.failures}),
        },
        StallAction::Retarget(next),
        StallAction::EnableAutoSelect,
        StallAction::DispatchStallStop {
            game: from_raw.to_string(),
            context: "channel-fetch-failed",
        },
    ]
}

// --- no-progress tracking -------------------------------------------------------

fn watching_id(w: &Watching) -> String {
    w.channel_id.as_deref().unwrap_or(&w.id).trim().to_string()
}

fn watching_login(w: &Watching) -> String {
    w.login.as_deref().unwrap_or(&w.name).trim().to_lowercase()
}

fn is_same_as_watching(channel: &ChannelInfo, w: &Watching) -> bool {
    let id = watching_id(w);
    if !id.is_empty() && channel.id == id {
        return true;
    }
    let login = watching_login(w);
    !login.is_empty() && channel.login.trim().to_lowercase() == login
}

/// `game:dropId`; stable across channel switches within the same game.
pub fn build_watch_stall_tracker_key(w: &Watching, drop_id: &str) -> String {
    format!("{}:{}", w.game.trim().to_lowercase(), drop_id)
}

pub struct StallEvaluation {
    pub tracker: WatchStallTracker,
    pub should_recover: bool,
}

pub fn evaluate_no_progress_stall(
    tracker: Option<&WatchStallTracker>,
    key: &str,
    earned_minutes: f64,
    now: i64,
    no_progress_window_ms: i64,
    action_cooldown_ms: i64,
) -> StallEvaluation {
    let Some(t) = tracker.filter(|t| t.key == key) else {
        return StallEvaluation {
            tracker: WatchStallTracker {
                key: key.to_string(),
                last_earned_minutes: earned_minutes,
                last_progress_at: now,
                last_action_at: 0,
                recovery_count: 0,
                tried_channel_ids: None,
                last_switch_at: None,
            },
            should_recover: false,
        };
    };
    if earned_minutes != t.last_earned_minutes {
        return StallEvaluation {
            tracker: WatchStallTracker {
                last_earned_minutes: earned_minutes,
                last_progress_at: now,
                recovery_count: 0,
                tried_channel_ids: None,
                last_switch_at: None,
                ..t.clone()
            },
            should_recover: false,
        };
    }
    let wait = |tracker: &WatchStallTracker| StallEvaluation {
        tracker: tracker.clone(),
        should_recover: false,
    };
    if now - t.last_progress_at < no_progress_window_ms {
        return wait(t);
    }
    if now - t.last_action_at < action_cooldown_ms {
        return wait(t);
    }
    let switch_grace = STALL_CHANNEL_SWITCH_GRACE_MS.min(no_progress_window_ms);
    if t.last_switch_at.is_some_and(|at| now - at < switch_grace) {
        return wait(t);
    }
    StallEvaluation {
        tracker: WatchStallTracker {
            last_action_at: now,
            recovery_count: t.recovery_count + 1,
            ..t.clone()
        },
        should_recover: true,
    }
}

pub struct ProbeCheck<'a> {
    pub tracker: Option<&'a WatchStallTracker>,
    pub key: &'a str,
    pub now: i64,
    pub no_progress_window_ms: i64,
    pub probe_lead_ms: i64,
    pub last_watch_ok: i64,
    pub watch_ping_grace_ms: i64,
    pub last_probe_at: i64,
    pub probe_cooldown_ms: i64,
}

pub fn should_probe_no_progress_confirmation(p: &ProbeCheck) -> bool {
    let Some(t) = p.tracker.filter(|t| t.key == p.key) else {
        return false;
    };
    if p.last_watch_ok <= t.last_progress_at {
        return false;
    }
    if p.now - p.last_watch_ok > p.watch_ping_grace_ms {
        return false;
    }
    let probe_at = t.last_progress_at + (p.no_progress_window_ms - p.probe_lead_ms).max(0);
    if p.now < probe_at || p.now >= t.last_progress_at + p.no_progress_window_ms {
        return false;
    }
    !(p.last_probe_at >= t.last_progress_at && p.now - p.last_probe_at < p.probe_cooldown_ms)
}

/// First live channel (other than the watched one and the excluded ones) that can
/// farm a drop with these channel restrictions.
pub fn pick_stall_recovery_channel<'a>(
    channels: &'a [ChannelInfo],
    watching: &Watching,
    allowed_ids: Option<&[String]>,
    allowed_logins: Option<&[String]>,
    exclude_channel_ids: &[String],
) -> Option<&'a ChannelInfo> {
    let restriction = Restriction::new(allowed_ids.unwrap_or(&[]), allowed_logins.unwrap_or(&[]));
    channels.iter().find(|c| {
        !is_same_as_watching(c, watching)
            && !exclude_channel_ids.contains(&c.id)
            && restriction.allows_channel(c)
    })
}

pub struct NoProgressInput<'a> {
    pub watching: &'a Watching,
    pub active_drop: &'a ActiveDropInfo,
    pub target_game: &'a str,
    pub active_target_game: &'a str,
    pub channels: &'a [ChannelInfo],
    pub last_watch_ok: i64,
    pub now: i64,
    pub tracker: Option<&'a WatchStallTracker>,
    pub confirmation_probe: Option<&'a WatchConfirmationProbe>,
    pub next_target_game: &'a dyn Fn(&str) -> String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoProgressDecision {
    pub actions: Vec<StallAction>,
    pub tracker: Option<WatchStallTracker>,
    pub confirmation_probe: Option<WatchConfirmationProbe>,
}

/// Watching with an active drop: track progress, probe the inventory once just
/// before the window elapses, then switch channels (small budget), refresh when no
/// alternate is visible, and finally give up on the game.
pub fn decide_no_progress_recovery(input: &NoProgressInput) -> NoProgressDecision {
    let drop_id = input.active_drop.id.trim();
    if drop_id.is_empty() {
        return NoProgressDecision {
            actions: vec![],
            tracker: None,
            confirmation_probe: None,
        };
    }
    let now = input.now;
    let mut actions = Vec::new();
    let earned = input.active_drop.earned_minutes;
    let earned = if earned.is_nan() {
        0.0
    } else {
        earned.max(0.0)
    };
    let key = build_watch_stall_tracker_key(input.watching, drop_id);
    let near_end = input.active_drop.remaining_minutes <= CLAIM_PROBE_NEAR_END_MINUTES;
    let window = if near_end {
        STALL_NO_PROGRESS_WINDOW_NEAR_END_MS
    } else {
        STALL_NO_PROGRESS_WINDOW_MS
    };
    let eval = evaluate_no_progress_stall(
        input.tracker,
        &key,
        earned,
        now,
        window,
        STALL_RECOVERY_COOLDOWN_MS,
    );
    let mut probe = input
        .confirmation_probe
        .filter(|p| p.key == key && p.baseline_progress_at >= eval.tracker.last_progress_at)
        .cloned();
    let probe_lead_ms = (2 * 60_000).min(window / 3);
    let last_probe_at = probe
        .as_ref()
        .filter(|p| p.baseline_progress_at == eval.tracker.last_progress_at)
        .map_or(0, |p| p.last_probe_at);
    if should_probe_no_progress_confirmation(&ProbeCheck {
        tracker: Some(&eval.tracker),
        key: &key,
        now,
        no_progress_window_ms: window,
        probe_lead_ms,
        last_watch_ok: input.last_watch_ok,
        watch_ping_grace_ms: WATCH_INTERVAL_MS + 30_000,
        last_probe_at,
        probe_cooldown_ms: STALL_CONFIRMATION_PROBE_COOLDOWN_MS,
    }) {
        probe = Some(WatchConfirmationProbe {
            key: key.clone(),
            baseline_progress_at: eval.tracker.last_progress_at,
            last_probe_at: now,
        });
        actions.push(StallAction::Log {
            message: "watch-engine: confirmation probe",
            data: json!({
                "reason": "stall-no-progress-confirmation-probe",
                "key": key,
                "noProgressWindowMs": window,
                "probeLeadMs": probe_lead_ms,
                "lastConfirmedProgressMsAgo": (now - eval.tracker.last_progress_at).max(0),
            }),
        });
        actions.push(StallAction::RefreshInventory);
    }
    if !eval.should_recover {
        return NoProgressDecision {
            actions,
            tracker: Some(eval.tracker),
            confirmation_probe: probe,
        };
    }
    let max_attempts = if near_end {
        STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS_NEAR_END
    } else {
        STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS
    };
    let attempts = eval.tracker.recovery_count;
    let stalled_game = first_trimmed(&[
        input.active_target_game,
        input.target_game,
        &input.watching.game,
    ]);

    if attempts <= max_attempts {
        let tried = eval.tracker.tried_channel_ids.clone().unwrap_or_else(|| {
            let id = watching_id(input.watching);
            if id.is_empty() {
                vec![]
            } else {
                vec![id]
            }
        });
        if let Some(next) = pick_stall_recovery_channel(
            input.channels,
            input.watching,
            input.active_drop.allowed_channel_ids.as_deref(),
            input.active_drop.allowed_channel_logins.as_deref(),
            &tried,
        ) {
            actions.push(StallAction::SwitchChannel(Box::new(next.clone())));
            let mut tried = tried;
            tried.push(next.id.clone());
            return NoProgressDecision {
                actions,
                tracker: Some(WatchStallTracker {
                    tried_channel_ids: Some(tried),
                    last_switch_at: Some(now),
                    ..eval.tracker
                }),
                confirmation_probe: probe,
            };
        }
        // No alternate channel visible: refresh state before a game-level retarget,
        // so a briefly stale snapshot doesn't make us jump targets.
        actions.push(StallAction::Log {
            message: "watch-engine: no-progress refresh",
            data: json!({
                "reason": "stall-no-progress-refresh",
                "game": or_null(stalled_game),
                "nearEndProbe": near_end,
                "noProgressWindowMs": window,
                "attempts": attempts,
                "maxChannelRecoveryAttempts": max_attempts,
            }),
        });
        if !stalled_game.is_empty() {
            actions.push(StallAction::RefreshChannels(stalled_game.to_string()));
        }
        actions.push(StallAction::RefreshInventory);
        return NoProgressDecision {
            actions,
            tracker: Some(eval.tracker),
            confirmation_probe: probe,
        };
    }
    actions.push(StallAction::Log {
        message: "watch-engine: retarget escalation",
        data: json!({
            "reason": "stall-no-progress-recovery-budget",
            "from": or_null(input.active_target_game),
            "nearEndProbe": near_end,
            "noProgressWindowMs": window,
            "attempts": attempts,
            "maxChannelRecoveryAttempts": max_attempts,
        }),
    });
    give_up_on_game(
        &mut actions,
        stalled_game,
        input.active_target_game,
        input.target_game,
        input.next_target_game,
        NO_PROGRESS_GAME_COOLDOWN_MS,
        CooldownReason::StallNoProgress,
        "stall-no-progress-direct",
        "stall-no-progress",
    );
    NoProgressDecision {
        actions,
        tracker: Some(eval.tracker),
        confirmation_probe: probe,
    }
}

/// Shared tail of both watching branches: cooldown, retarget (if there is a next
/// target), auto-select on, stop watching, stall-stop.
#[allow(clippy::too_many_arguments)]
fn give_up_on_game(
    actions: &mut Vec<StallAction>,
    stalled_game: &str,
    active_target_game: &str,
    target_game: &str,
    next_target_game: &dyn Fn(&str) -> String,
    cooldown_ms: i64,
    reason: CooldownReason,
    retarget_reason: &'static str,
    context: &'static str,
) {
    actions.push(StallAction::SetCooldown {
        game: stalled_game.to_string(),
        duration_ms: cooldown_ms,
        reason,
    });
    let current = first_trimmed(&[active_target_game, target_game]);
    let next = if current.is_empty() {
        String::new()
    } else {
        next_target_game(current)
    };
    if !next.is_empty() {
        actions.push(StallAction::Log {
            message: "watch-engine: retarget",
            data: json!({"reason": retarget_reason, "from": active_target_game, "to": next}),
        });
        actions.push(StallAction::Retarget(next));
    }
    actions.push(StallAction::EnableAutoSelect);
    actions.push(StallAction::StopWatching);
    actions.push(StallAction::DispatchStallStop {
        game: first_raw(&[stalled_game, active_target_game]).to_string(),
        context,
    });
}

// --- watching, but no farmable drop -------------------------------------------

pub struct WatchingNoFarmableInput<'a> {
    pub watching: &'a Watching,
    pub target_game: &'a str,
    pub active_target_game: &'a str,
    pub channel_allowlist: Option<&'a ChannelAllowlist>,
    pub channels: &'a [ChannelInfo],
    pub channels_loading: bool,
    pub target_drops: &'a [InventoryItem],
    pub no_farmable: Option<&'a NoFarmableMarker>,
    pub now: i64,
    pub next_target_game: &'a dyn Fn(&str) -> String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchingNoFarmableDecision {
    pub actions: Vec<StallAction>,
    pub no_farmable: Option<NoFarmableMarker>,
    pub reset_stall_tracking: bool,
}

/// Watching, but no farmable drop: give the inventory a grace window, then try
/// channels of in-progress drops, then any allowed channel when on the wrong
/// game, and only then give up on the game.
pub fn decide_watching_no_farmable(input: &WatchingNoFarmableInput) -> WatchingNoFarmableDecision {
    let wait = |marker: Option<NoFarmableMarker>| WatchingNoFarmableDecision {
        actions: vec![],
        no_farmable: marker,
        reset_stall_tracking: false,
    };
    let switch = |c: &ChannelInfo| WatchingNoFarmableDecision {
        actions: vec![StallAction::SwitchChannel(Box::new(c.clone()))],
        no_farmable: None,
        reset_stall_tracking: false,
    };
    let Some(marker) = input.no_farmable.filter(|m| m.key == input.target_game) else {
        return wait(Some(NoFarmableMarker {
            key: input.target_game.to_string(),
            since_at: input.now,
        }));
    };
    if input.now - marker.since_at < NO_FARMABLE_DROP_GRACE_MS {
        return wait(Some(marker.clone()));
    }
    // Only `channelsLoading` gates here (not refreshing), like the original.
    if input.channels_loading && input.channels.is_empty() {
        return wait(Some(marker.clone()));
    }
    for drop in input
        .target_drops
        .iter()
        .filter(|d| d.status == InventoryStatus::Progress && can_earn_drop(d, Category::InProgress))
    {
        if let Some(next) = pick_stall_recovery_channel(
            input.channels,
            input.watching,
            drop.allowed_channel_ids.as_deref(),
            drop.allowed_channel_logins.as_deref(),
            &[],
        ) {
            return switch(next);
        }
    }
    let restriction = Restriction::from_allowlist(input.channel_allowlist);
    let fallback = if restriction.has_constraints() {
        input
            .channels
            .iter()
            .find(|c| restriction.allows_channel(c))
    } else {
        input.channels.first()
    };
    if let Some(fallback) = fallback {
        if !same_game_name(&input.watching.game, input.target_game) {
            return switch(fallback);
        }
    }
    let stalled_game = first_trimmed(&[
        input.active_target_game,
        input.target_game,
        &input.watching.game,
    ]);
    let mut actions = Vec::new();
    give_up_on_game(
        &mut actions,
        stalled_game,
        input.active_target_game,
        input.target_game,
        input.next_target_game,
        NO_FARMABLE_GAME_COOLDOWN_MS,
        CooldownReason::StallNoFarmable,
        "stall-no-farmable-direct",
        "stall-no-farmable",
    );
    WatchingNoFarmableDecision {
        actions,
        no_farmable: None,
        reset_stall_tracking: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::raw_item;
    use serde_json::json;

    fn ch(id: &str, login: &str) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            login: login.into(),
            display_name: login.into(),
            game: "Rust".into(),
            ..Default::default()
        }
    }

    fn watching(id: &str, login: &str, game: &str) -> Watching {
        Watching {
            id: id.into(),
            channel_id: Some(id.into()),
            login: Some(login.into()),
            name: login.into(),
            game: game.into(),
            stream_id: None,
        }
    }

    fn kinds(actions: &[StallAction]) -> Vec<&'static str> {
        actions.iter().map(StallAction::kind).collect()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // --- helpers ---

    #[test]
    fn tracker_key_is_stable_per_game() {
        assert_eq!(
            build_watch_stall_tracker_key(&watching("chan-1", "alpha", "Game"), "drop-1"),
            "game:drop-1"
        );
        assert_eq!(
            build_watch_stall_tracker_key(&watching("chan-2", "beta", "Game"), "drop-1"),
            "game:drop-1"
        );
    }

    fn eval(t: Option<&WatchStallTracker>, earned: f64, now: i64, cd: i64) -> StallEvaluation {
        evaluate_no_progress_stall(t, "k", earned, now, 10_000, cd)
    }

    #[test]
    fn no_recovery_before_window() {
        let init = eval(None, 5.0, 1_000, 1_000);
        assert!(!eval(Some(&init.tracker), 5.0, 5_000, 1_000).should_recover);
    }

    #[test]
    fn recovery_after_window_respects_cooldown() {
        let init = eval(None, 5.0, 0, 5_000);
        let first = eval(Some(&init.tracker), 5.0, 10_001, 5_000);
        assert!(first.should_recover);
        assert_eq!(first.tracker.recovery_count, 1);
        assert!(!eval(Some(&first.tracker), 5.0, 12_000, 5_000).should_recover);
    }

    #[test]
    fn recovery_count_increments_and_resets_on_progress() {
        let init = eval(None, 5.0, 0, 1_000);
        let first = eval(Some(&init.tracker), 5.0, 10_001, 1_000);
        let second = eval(Some(&first.tracker), 5.0, 11_002, 1_000);
        assert!(second.should_recover);
        assert_eq!(second.tracker.recovery_count, 2);
        let progressed = eval(Some(&second.tracker), 6.0, 12_000, 1_000);
        assert!(!progressed.should_recover);
        assert_eq!(progressed.tracker.recovery_count, 0);
    }

    #[test]
    fn progress_restarts_the_window() {
        let init = eval(None, 5.0, 0, 1_000);
        let progressed = eval(Some(&init.tracker), 6.0, 8_000, 1_000);
        assert!(!eval(Some(&progressed.tracker), 6.0, 12_000, 1_000).should_recover);
    }

    fn probe_check(t: &WatchStallTracker, now: i64, last_ok: i64, last_probe: i64) -> bool {
        should_probe_no_progress_confirmation(&ProbeCheck {
            tracker: Some(t),
            key: "k",
            now,
            no_progress_window_ms: 15 * 60_000,
            probe_lead_ms: 2 * 60_000,
            last_watch_ok: last_ok,
            watch_ping_grace_ms: 90_000,
            last_probe_at: last_probe,
            probe_cooldown_ms: 60_000,
        })
    }

    #[test]
    fn confirmation_probe_rules() {
        let t = evaluate_no_progress_stall(None, "k", 5.0, 0, 15 * 60_000, 1_000).tracker;
        let m = 60_000;
        assert!(probe_check(&t, 13 * m, 12 * m + 30_000, 0));
        // no recent watch ping
        assert!(!probe_check(&t, 13 * m, 11 * m, 0));
        // window already over
        assert!(!probe_check(&t, 15 * m, 14 * m + 30_000, 0));
        // probe cooldown for the same baseline
        assert!(!probe_check(&t, 13 * m + 30_000, 13 * m, 13 * m));
    }

    #[test]
    fn picks_first_farmable_alternative() {
        let w = watching("1", "alpha", "Game");
        let channels = vec![ch("1", "alpha"), ch("2", "beta"), ch("3", "gamma")];
        let picked = pick_stall_recovery_channel(&channels, &w, Some(&strings(&["3"])), None, &[]);
        assert_eq!(picked.map(|c| c.id.as_str()), Some("3"));

        let channels = vec![ch("1", "alpha"), ch("2", "alpha2")];
        let picked = pick_stall_recovery_channel(
            &channels,
            &w,
            Some(&strings(&["999"])),
            Some(&strings(&["nobody"])),
            &[],
        );
        assert!(picked.is_none());
    }

    // --- decideIdleNoFarmable ---

    fn dota(_: &str) -> String {
        "Dota 2".into()
    }
    fn none(_: &str) -> String {
        String::new()
    }

    struct IdleCase {
        auto_select: bool,
        target: &'static str,
        allowlist: ChannelAllowlist,
        channels: Vec<ChannelInfo>,
        channels_game: &'static str,
        loading: bool,
        marker: Option<NoFarmableMarker>,
        next: fn(&str) -> String,
        actionable: fn(&str) -> bool,
        now: i64,
        fetched_at: Option<i64>,
    }

    impl Default for IdleCase {
        fn default() -> Self {
            Self {
                auto_select: true,
                target: "Rust",
                allowlist: ChannelAllowlist {
                    ids: strings(&["allowed-1"]),
                    logins: vec![],
                },
                channels: vec![ch("other-1", "other-1")],
                channels_game: "Rust",
                loading: false,
                marker: None,
                next: dota,
                actionable: |_| true,
                now: 100_000,
                fetched_at: Some(99_000),
            }
        }
    }

    impl IdleCase {
        fn run(&self) -> StallDecision {
            decide_idle_no_farmable(&IdleNoFarmableInput {
                allow_watching: true,
                auto_select_enabled: self.auto_select,
                target_game: self.target,
                active_target_game: "Rust",
                channel_allowlist: Some(&self.allowlist),
                channels: &self.channels,
                channels_game: self.channels_game,
                channels_loading: self.loading,
                channels_refreshing: false,
                channels_fetched_at: self.fetched_at,
                no_farmable: self.marker.as_ref(),
                next_target_game: &self.next,
                is_game_actionable: &self.actionable,
                now: self.now,
            })
        }
    }

    fn marker(key: &str, since_at: i64) -> NoFarmableMarker {
        NoFarmableMarker {
            key: key.into(),
            since_at,
        }
    }

    #[test]
    fn idle_waits_for_the_targets_own_snapshot() {
        for game in ["", "Dota 2"] {
            let d = IdleCase {
                channels: vec![],
                channels_game: game,
                marker: Some(marker("Rust", 1)),
                ..Default::default()
            }
            .run();
            assert!(d.actions.is_empty());
            assert_eq!(d.no_farmable, Some(marker("Rust", 1)));
        }
        let d = IdleCase {
            channels: vec![],
            channels_game: " Rust ",
            ..Default::default()
        }
        .run();
        assert!(kinds(&d.actions).contains(&"set-cooldown"));
    }

    #[test]
    fn idle_noops() {
        let off = IdleCase {
            auto_select: false,
            ..Default::default()
        }
        .run();
        assert!(off.actions.is_empty() && off.no_farmable.is_none());
        let no_target = IdleCase {
            target: "",
            ..Default::default()
        }
        .run();
        assert!(no_target.actions.is_empty() && no_target.no_farmable.is_none());
        let open = IdleCase {
            allowlist: ChannelAllowlist::default(),
            ..Default::default()
        }
        .run();
        assert!(open.actions.is_empty() && open.no_farmable.is_none());
        let loading = IdleCase {
            channels: vec![],
            loading: true,
            marker: Some(marker("Rust", 1)),
            ..Default::default()
        }
        .run();
        assert_eq!(loading.no_farmable, Some(marker("Rust", 1)));
        let live = IdleCase {
            channels: vec![ch("allowed-1", "allowed-1")],
            ..Default::default()
        }
        .run();
        assert!(live.actions.is_empty() && live.no_farmable.is_none());
    }

    fn open_case() -> IdleCase {
        IdleCase {
            allowlist: ChannelAllowlist::default(),
            channels: vec![],
            ..Default::default()
        }
    }

    #[test]
    fn idle_without_any_live_channel_moves_on_after_the_grace() {
        // First empty snapshot: mark it and fetch the list again.
        let first = open_case().run();
        assert_eq!(first.actions, [StallAction::RefreshChannels("Rust".into())]);
        assert_eq!(first.no_farmable, Some(marker("Rust", 100_000)));
        // Still within the grace: wait.
        let early = IdleCase {
            marker: Some(marker("Rust", 100_000 - NO_FARMABLE_DROP_GRACE_MS + 1)),
            ..open_case()
        }
        .run();
        assert!(early.actions.is_empty());
        assert!(early.no_farmable.is_some());
        // Grace over, but no list arrived since the mark: fetch again, no retarget.
        let unconfirmed = IdleCase {
            marker: Some(marker("Rust", 100_000 - NO_FARMABLE_DROP_GRACE_MS)),
            fetched_at: Some(100_000 - NO_FARMABLE_DROP_GRACE_MS),
            ..open_case()
        }
        .run();
        assert_eq!(
            unconfirmed.actions,
            [StallAction::RefreshChannels("Rust".into())]
        );
        assert_eq!(unconfirmed.no_farmable, Some(marker("Rust", 100_000)));
        // Confirmed by a newer empty list: cool down and retarget like the restricted case.
        let d = IdleCase {
            marker: Some(marker("Rust", 100_000 - NO_FARMABLE_DROP_GRACE_MS)),
            ..open_case()
        }
        .run();
        assert!(d.no_farmable.is_none());
        assert_eq!(
            kinds(&d.actions),
            [
                "set-cooldown",
                "log",
                "log",
                "retarget",
                "enable-auto-select",
                "dispatch-stall-stop"
            ]
        );
        assert_eq!(d.actions[3], StallAction::Retarget("Dota 2".into()));
    }

    #[test]
    fn idle_without_any_live_channel_waits_when_nothing_else_can_be_farmed() {
        let confirmed = Some(marker("Rust", 0));
        let no_next = IdleCase {
            next: none,
            marker: confirmed.clone(),
            ..open_case()
        }
        .run();
        assert!(no_next.actions.is_empty() && no_next.no_farmable.is_none());
        let next_not_farmable = IdleCase {
            actionable: |_| false,
            marker: confirmed,
            ..open_case()
        }
        .run();
        assert!(next_not_farmable.actions.is_empty() && next_not_farmable.no_farmable.is_none());
    }

    #[test]
    fn idle_without_any_live_channel_waits_for_the_targets_list() {
        let confirmed = Some(marker("Rust", 0));
        let loading = IdleCase {
            loading: true,
            marker: confirmed.clone(),
            ..open_case()
        }
        .run();
        assert!(loading.actions.is_empty());
        let other_game = IdleCase {
            channels_game: "Dota 2",
            marker: confirmed.clone(),
            ..open_case()
        }
        .run();
        assert!(other_game.actions.is_empty());
        // A marker of another game does not count: start over for this one.
        let stale = IdleCase {
            marker: Some(marker("Dota 2", 0)),
            ..open_case()
        }
        .run();
        assert_eq!(stale.actions, [StallAction::RefreshChannels("Rust".into())]);
        assert_eq!(stale.no_farmable, Some(marker("Rust", 100_000)));
    }

    #[test]
    fn idle_escalates_without_allowlisted_channel() {
        let d = IdleCase::default().run();
        assert!(d.no_farmable.is_none());
        assert_eq!(
            kinds(&d.actions),
            [
                "set-cooldown",
                "log",
                "log",
                "retarget",
                "enable-auto-select",
                "dispatch-stall-stop"
            ]
        );
        assert_eq!(
            d.actions[0],
            StallAction::SetCooldown {
                game: "Rust".into(),
                duration_ms: NO_FARMABLE_GAME_COOLDOWN_MS,
                reason: CooldownReason::StallNoFarmable
            }
        );
        assert_eq!(
            d.actions[1],
            StallAction::Log {
                message: "watch-engine: no-farmable idle evaluate",
                data: json!({"from": "Rust", "to": "Dota 2", "channelsCount": 1, "allowlistActive": true})
            }
        );
        assert_eq!(
            d.actions[2],
            StallAction::Log {
                message: "watch-engine: retarget",
                data: json!({"reason": "stall-no-farmable-idle", "from": "Rust", "to": "Dota 2"})
            }
        );
        assert_eq!(d.actions[3], StallAction::Retarget("Dota 2".into()));
        assert_eq!(
            d.actions[5],
            StallAction::DispatchStallStop {
                game: "Rust".into(),
                context: "stall-no-farmable"
            }
        );
    }

    #[test]
    fn idle_logs_retarget_skip_without_next_target() {
        let d = IdleCase {
            next: none,
            ..Default::default()
        }
        .run();
        assert_eq!(
            kinds(&d.actions),
            [
                "set-cooldown",
                "log",
                "log",
                "enable-auto-select",
                "dispatch-stall-stop"
            ]
        );
        assert_eq!(
            d.actions[2],
            StallAction::Log {
                message: "watch-engine: retarget skipped",
                data: json!({"reason": "stall-no-farmable-idle-no-next-target", "from": "Rust"})
            }
        );
    }

    // --- decideWatchingNoFarmable ---

    fn progress_drop(id: &str, logins: &[&str], status: &str) -> InventoryItem {
        raw_item(json!({
            "id": id, "status": status, "earnedMinutes": 5, "requiredMinutes": 60,
            "game": "Rust", "allowedChannelLogins": logins,
        }))
    }

    struct WatchingCase {
        watching: Watching,
        allowlist: ChannelAllowlist,
        channels: Vec<ChannelInfo>,
        loading: bool,
        drops: Vec<InventoryItem>,
        marker: Option<NoFarmableMarker>,
        next: fn(&str) -> String,
    }

    impl Default for WatchingCase {
        fn default() -> Self {
            Self {
                watching: watching("w1", "streamer", "Rust"),
                allowlist: ChannelAllowlist::default(),
                channels: vec![ch("w1", "streamer"), ch("c2", "other")],
                loading: false,
                drops: vec![],
                marker: None,
                next: dota,
            }
        }
    }

    impl WatchingCase {
        fn run(&self) -> WatchingNoFarmableDecision {
            decide_watching_no_farmable(&WatchingNoFarmableInput {
                watching: &self.watching,
                target_game: "Rust",
                active_target_game: "Rust",
                channel_allowlist: Some(&self.allowlist),
                channels: &self.channels,
                channels_loading: self.loading,
                target_drops: &self.drops,
                no_farmable: self.marker.as_ref(),
                now: 100_000,
                next_target_game: &self.next,
            })
        }
        fn switched_to(&self, idx: usize) -> Vec<StallAction> {
            vec![StallAction::SwitchChannel(Box::new(
                self.channels[idx].clone(),
            ))]
        }
    }

    #[test]
    fn watching_grace_period() {
        let first = WatchingCase::default().run();
        assert_eq!(
            first,
            WatchingNoFarmableDecision {
                actions: vec![],
                no_farmable: Some(marker("Rust", 100_000)),
                reset_stall_tracking: false
            }
        );
        let other_target = WatchingCase {
            marker: Some(marker("Dota 2", 1)),
            ..Default::default()
        }
        .run();
        assert_eq!(other_target.no_farmable, Some(marker("Rust", 100_000)));
        let m = marker("Rust", 100_000 - NO_FARMABLE_DROP_GRACE_MS + 1);
        let inside = WatchingCase {
            marker: Some(m.clone()),
            ..Default::default()
        }
        .run();
        assert!(inside.actions.is_empty());
        assert_eq!(inside.no_farmable, Some(m));
        let loading = WatchingCase {
            channels: vec![],
            loading: true,
            marker: Some(marker("Rust", 1)),
            ..Default::default()
        }
        .run();
        assert_eq!(loading.no_farmable, Some(marker("Rust", 1)));
    }

    #[test]
    fn watching_switches_to_candidate_channel() {
        let s = WatchingCase {
            marker: Some(marker("Rust", 1)),
            drops: vec![progress_drop("d1", &["other"], "progress")],
            ..Default::default()
        };
        let d = s.run();
        assert_eq!(d.actions, s.switched_to(1));
        assert!(d.no_farmable.is_none());
        assert!(!d.reset_stall_tracking);

        let s = WatchingCase {
            marker: Some(marker("Rust", 1)),
            drops: vec![
                progress_drop("d1", &["nobody-live"], "progress"),
                progress_drop("d2", &["other"], "progress"),
            ],
            ..Default::default()
        };
        assert_eq!(s.run().actions, s.switched_to(1));
    }

    #[test]
    fn watching_wrong_game_fallback() {
        let s = WatchingCase {
            watching: watching("w1", "streamer", "Other Game"),
            marker: Some(marker("Rust", 1)),
            ..Default::default()
        };
        assert_eq!(s.run().actions, s.switched_to(0));
        let s = WatchingCase {
            watching: watching("w1", "streamer", "Other Game"),
            allowlist: ChannelAllowlist {
                ids: vec![],
                logins: strings(&["other"]),
            },
            marker: Some(marker("Rust", 1)),
            ..Default::default()
        };
        assert_eq!(s.run().actions, s.switched_to(1));
    }

    #[test]
    fn watching_escalates_after_grace() {
        let d = WatchingCase {
            marker: Some(marker("Rust", 1)),
            ..Default::default()
        }
        .run();
        let full = [
            "set-cooldown",
            "log",
            "retarget",
            "enable-auto-select",
            "stop-watching",
            "dispatch-stall-stop",
        ];
        assert_eq!(kinds(&d.actions), full);
        assert!(d.no_farmable.is_none());
        assert!(d.reset_stall_tracking);
        assert_eq!(
            d.actions[1],
            StallAction::Log {
                message: "watch-engine: retarget",
                data: json!({"reason": "stall-no-farmable-direct", "from": "Rust", "to": "Dota 2"})
            }
        );

        let d = WatchingCase {
            marker: Some(marker("Rust", 1)),
            next: none,
            ..Default::default()
        }
        .run();
        assert_eq!(
            kinds(&d.actions),
            [
                "set-cooldown",
                "enable-auto-select",
                "stop-watching",
                "dispatch-stall-stop"
            ]
        );
        assert!(d.reset_stall_tracking);

        let d = WatchingCase {
            marker: Some(marker("Rust", 1)),
            drops: vec![progress_drop("d3", &["other"], "claimed")],
            ..Default::default()
        }
        .run();
        assert_eq!(kinds(&d.actions), full);
    }

    // --- decideNoProgressRecovery ---

    const KEY: &str = "rust:d1";

    fn active(logins: Option<&[&str]>, remaining: f64) -> ActiveDropInfo {
        ActiveDropInfo {
            id: "d1".into(),
            title: "Drop".into(),
            required_minutes: 60.0,
            earned_minutes: 10.0,
            remaining_minutes: remaining,
            allowed_channel_logins: logins.map(|l| strings(l).into()),
            ..Default::default()
        }
    }

    fn tracker(recovery_count: u32) -> WatchStallTracker {
        WatchStallTracker {
            key: KEY.into(),
            last_earned_minutes: 10.0,
            last_progress_at: 0,
            last_action_at: 0,
            recovery_count,
            tried_channel_ids: None,
            last_switch_at: None,
        }
    }

    struct NoProgressCase {
        watching: Watching,
        drop: ActiveDropInfo,
        channels: Vec<ChannelInfo>,
        last_watch_ok: i64,
        now: i64,
        tracker: Option<WatchStallTracker>,
        probe: Option<WatchConfirmationProbe>,
    }

    impl Default for NoProgressCase {
        fn default() -> Self {
            Self {
                watching: watching("w1", "streamer", "Rust"),
                drop: active(Some(&["other"]), 50.0),
                channels: vec![ch("w1", "streamer"), ch("c2", "other")],
                last_watch_ok: 0,
                now: 1_000_000,
                tracker: None,
                probe: None,
            }
        }
    }

    impl NoProgressCase {
        fn run(&self) -> NoProgressDecision {
            decide_no_progress_recovery(&NoProgressInput {
                watching: &self.watching,
                active_drop: &self.drop,
                target_game: "Rust",
                active_target_game: "Rust",
                channels: &self.channels,
                last_watch_ok: self.last_watch_ok,
                now: self.now,
                tracker: self.tracker.as_ref(),
                confirmation_probe: self.probe.as_ref(),
                next_target_game: &dota,
            })
        }
    }

    fn log_data(a: &StallAction) -> &Value {
        match a {
            StallAction::Log { data, .. } => data,
            other => panic!("not a log: {other:?}"),
        }
    }

    #[test]
    fn no_progress_blank_drop_and_seed() {
        let mut drop = active(Some(&["other"]), 50.0);
        drop.id = "  ".into();
        let d = NoProgressCase {
            drop,
            ..Default::default()
        }
        .run();
        assert_eq!(
            d,
            NoProgressDecision {
                actions: vec![],
                tracker: None,
                confirmation_probe: None
            }
        );

        let d = NoProgressCase::default().run();
        assert!(d.actions.is_empty());
        assert_eq!(
            d.tracker,
            Some(WatchStallTracker {
                last_progress_at: 1_000_000,
                ..tracker(0)
            })
        );
    }

    #[test]
    fn no_progress_confirmation_probe() {
        let now = STALL_NO_PROGRESS_WINDOW_MS - 60_000;
        let d = NoProgressCase {
            tracker: Some(tracker(0)),
            now,
            last_watch_ok: now - 1_000,
            ..Default::default()
        }
        .run();
        assert_eq!(kinds(&d.actions), ["log", "refresh-inventory"]);
        assert_eq!(
            d.actions[0],
            StallAction::Log {
                message: "watch-engine: confirmation probe",
                data: json!({
                    "reason": "stall-no-progress-confirmation-probe",
                    "key": KEY,
                    "noProgressWindowMs": STALL_NO_PROGRESS_WINDOW_MS,
                    "probeLeadMs": 2 * 60_000,
                    "lastConfirmedProgressMsAgo": now,
                })
            }
        );
        let fresh = WatchConfirmationProbe {
            key: KEY.into(),
            baseline_progress_at: 0,
            last_probe_at: now,
        };
        assert_eq!(d.confirmation_probe, Some(fresh.clone()));

        // a probe for another key does not suppress a fresh one
        let d = NoProgressCase {
            tracker: Some(tracker(0)),
            now,
            last_watch_ok: now - 1_000,
            probe: Some(WatchConfirmationProbe {
                key: "rust:other".into(),
                baseline_progress_at: 0,
                last_probe_at: now - 1_000,
            }),
            ..Default::default()
        }
        .run();
        assert_eq!(kinds(&d.actions), ["log", "refresh-inventory"]);
        assert_eq!(d.confirmation_probe, Some(fresh));

        // a recent probe for the same baseline is kept and suppresses a new one
        let recent = WatchConfirmationProbe {
            key: KEY.into(),
            baseline_progress_at: 0,
            last_probe_at: now - 1_000,
        };
        let d = NoProgressCase {
            tracker: Some(tracker(0)),
            now,
            last_watch_ok: now - 1_000,
            probe: Some(recent.clone()),
            ..Default::default()
        }
        .run();
        assert!(d.actions.is_empty());
        assert_eq!(d.confirmation_probe, Some(recent));
    }

    #[test]
    fn no_progress_switches_channel_first() {
        let s = NoProgressCase {
            tracker: Some(tracker(0)),
            now: STALL_NO_PROGRESS_WINDOW_MS + 1,
            ..Default::default()
        };
        let d = s.run();
        assert_eq!(
            d.actions,
            vec![StallAction::SwitchChannel(Box::new(s.channels[1].clone()))]
        );
        assert_eq!(d.tracker.unwrap().recovery_count, 1);
    }

    #[test]
    fn no_progress_refreshes_without_alternate() {
        for count in [0, 1] {
            let d = NoProgressCase {
                channels: vec![ch("w1", "streamer")],
                tracker: Some(tracker(count)),
                now: STALL_NO_PROGRESS_WINDOW_MS + 1,
                ..Default::default()
            }
            .run();
            assert_eq!(
                kinds(&d.actions),
                ["log", "refresh-channels", "refresh-inventory"]
            );
            assert_eq!(
                d.actions[0],
                StallAction::Log {
                    message: "watch-engine: no-progress refresh",
                    data: json!({
                        "reason": "stall-no-progress-refresh",
                        "game": "Rust",
                        "nearEndProbe": false,
                        "noProgressWindowMs": STALL_NO_PROGRESS_WINDOW_MS,
                        "attempts": count + 1,
                        "maxChannelRecoveryAttempts": STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS,
                    })
                }
            );
            assert_eq!(d.actions[1], StallAction::RefreshChannels("Rust".into()));
        }
    }

    #[test]
    fn no_progress_escalates_when_budget_exhausted() {
        let d = NoProgressCase {
            tracker: Some(tracker(2)),
            now: STALL_NO_PROGRESS_WINDOW_MS + 1,
            ..Default::default()
        }
        .run();
        let full = [
            "log",
            "set-cooldown",
            "log",
            "retarget",
            "enable-auto-select",
            "stop-watching",
            "dispatch-stall-stop",
        ];
        assert_eq!(kinds(&d.actions), full);
        assert_eq!(
            log_data(&d.actions[0]),
            &json!({
                "reason": "stall-no-progress-recovery-budget",
                "from": "Rust",
                "nearEndProbe": false,
                "noProgressWindowMs": STALL_NO_PROGRESS_WINDOW_MS,
                "attempts": 3,
                "maxChannelRecoveryAttempts": STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS,
            })
        );
        assert_eq!(
            log_data(&d.actions[2]),
            &json!({"reason": "stall-no-progress-direct", "from": "Rust", "to": "Dota 2"})
        );
        assert_eq!(
            d.actions[1],
            StallAction::SetCooldown {
                game: "Rust".into(),
                duration_ms: NO_PROGRESS_GAME_COOLDOWN_MS,
                reason: CooldownReason::StallNoProgress
            }
        );
        assert_eq!(
            d.actions.last(),
            Some(&StallAction::DispatchStallStop {
                game: "Rust".into(),
                context: "stall-no-progress"
            })
        );

        // near the end the budget is 1: the second recovery already escalates
        let d = NoProgressCase {
            drop: active(Some(&["other"]), 1.0),
            tracker: Some(tracker(1)),
            now: STALL_NO_PROGRESS_WINDOW_NEAR_END_MS + 1,
            ..Default::default()
        }
        .run();
        assert_eq!(kinds(&d.actions), full);
        let data = log_data(&d.actions[0]);
        assert_eq!(data["nearEndProbe"], json!(true));
        assert_eq!(
            data["noProgressWindowMs"],
            json!(STALL_NO_PROGRESS_WINDOW_NEAR_END_MS)
        );
        assert_eq!(data["attempts"], json!(2));
        assert_eq!(
            data["maxChannelRecoveryAttempts"],
            json!(STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS_NEAR_END)
        );
    }

    #[test]
    fn no_progress_channel_rotation() {
        let three = vec![ch("w1", "streamer"), ch("c2", "c2"), ch("c3", "c3")];
        let after = STALL_NO_PROGRESS_WINDOW_MS + 1;
        let switched = |c: &ChannelInfo| vec![StallAction::SwitchChannel(Box::new(c.clone()))];

        // remembers the stalled and the new channel
        let d = NoProgressCase {
            drop: active(None, 50.0),
            channels: three.clone(),
            tracker: Some(tracker(0)),
            now: after,
            ..Default::default()
        }
        .run();
        assert_eq!(d.actions, switched(&three[1]));
        let t = d.tracker.unwrap();
        assert_eq!(t.tried_channel_ids, Some(strings(&["w1", "c2"])));
        assert_eq!(t.last_switch_at, Some(after));

        let mid_stall = WatchStallTracker {
            last_action_at: after,
            recovery_count: 1,
            tried_channel_ids: Some(strings(&["w1", "c2"])),
            last_switch_at: Some(after),
            ..tracker(0)
        };
        let on_c2 = Watching {
            id: "c2".into(),
            channel_id: Some("c2".into()),
            login: Some("c2".into()),
            ..watching("w1", "streamer", "Rust")
        };

        // never switches back to a channel that already stalled
        let d = NoProgressCase {
            watching: on_c2.clone(),
            drop: active(None, 50.0),
            channels: three.clone(),
            tracker: Some(mid_stall.clone()),
            now: after + STALL_CHANNEL_SWITCH_GRACE_MS,
            ..Default::default()
        }
        .run();
        assert_eq!(d.actions, switched(&three[2]));

        // a freshly switched-to channel gets a grace period
        let d = NoProgressCase {
            watching: on_c2,
            drop: active(None, 50.0),
            channels: three,
            tracker: Some(mid_stall),
            now: after + 2 * 60_000,
            ..Default::default()
        }
        .run();
        assert!(d.actions.is_empty());
        assert_eq!(d.tracker.unwrap().recovery_count, 1);
    }

    #[test]
    fn channel_fetch_failures_move_an_idle_target_on() {
        fn decide_with(
            failures: u32,
            auto_select: bool,
            next: &str,
            has_channels: bool,
        ) -> Vec<StallAction> {
            decide_channel_fetch_failed(&ChannelFetchFailedInput {
                allow_watching: true,
                auto_select_enabled: auto_select,
                target_game: "A",
                active_target_game: "A",
                failures,
                has_channels,
                next_target_game: &|_| next.to_string(),
            })
        }
        let decide = |f, a, n| decide_with(f, a, n, false);
        // an older list still has channels to watch: keep the game
        assert!(decide_with(3, true, "B", true).is_empty());
        assert!(decide(2, true, "B").is_empty());
        assert!(decide(3, false, "B").is_empty());
        assert!(decide(3, true, "").is_empty());
        let actions = decide(3, true, "B");
        assert_eq!(
            actions[0],
            StallAction::SetCooldown {
                game: "A".into(),
                duration_ms: NO_FARMABLE_GAME_COOLDOWN_MS,
                reason: CooldownReason::ChannelFetchFailed,
            }
        );
        assert!(actions.contains(&StallAction::Retarget("B".into())));
        assert!(actions.contains(&StallAction::DispatchStallStop {
            game: "A".into(),
            context: "channel-fetch-failed",
        }));
    }
}
