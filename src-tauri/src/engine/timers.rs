//! Step 3 of the engine loop: the interval/timeout hooks as deadlines.
//! `timer_effects` runs at the end of each effect round and starts work whose
//! deadline passed; `next_wake` tells the runtime when to settle again.
//!
//! - watch ping (`useWatchPing`): immediate ping when the stream changes, then
//!   every 20 s ± 2 s after the previous result;
//! - inventory refresh (`useInventoryRefresh`): restarted on every watching
//!   change, first run after the minimum, then min..max with jitter;
//! - drop progress poll (`useDropProgressPoll`): baseline poll on watch start,
//!   then a check every 15 s that polls only after 60 s without confirmation;
//! - PubSub reconcile deadline (`PubSubReconciler`);
//! - auto-claim retry: a failed claim runs again when its backoff ends.

use serde_json::json;

use super::effects::{request_inventory_fetch, Io, Settled};
use super::policy::next_cooldown_expiry;
use super::stall::{NO_FARMABLE_DROP_GRACE_MS, WATCH_INTERVAL_MS};
use super::state::{Derived, EngineState};
use super::watch_engine::hold_expires_at;
use super::watch_session::{watch_ping_key, WATCH_JITTER_MS};
use super::Watching;

pub const MIN_INVENTORY_REFRESH_MS: i64 = 60 * 60_000;
pub const DROP_PROGRESS_TICK_MS: i64 = 15_000;
pub const DROP_PROGRESS_STALL_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    Watching,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timers {
    /// Ping loop key (`watch_ping_key`); "" = no loop.
    pub ping_key: String,
    pub ping_in_flight: bool,
    /// Next ping (0 = right away once the loop runs).
    pub ping_next_at: i64,
    /// When the current playback session started.
    pub session_started_at: i64,

    pub refresh_mode: Option<RefreshMode>,
    /// The watching value the refresh schedule was made for (the hook restarts on change).
    pub refresh_watching: Option<Watching>,
    pub refresh_next_at: i64,
    pub refresh_last_run: i64,
    pub refresh_in_flight: bool,

    pub poll_active: bool,
    pub poll_next_check_at: i64,
    pub poll_in_flight: bool,

    /// When failed auto-claims may be tried again (the backoff ends of the failed
    /// drops, sorted). The claim engine keeps the backoff per drop and skips drops
    /// that are not due yet, so these only say when to run it.
    pub claim_retries: Vec<i64>,

    /// xorshift state for the jitter; fixed seed keeps tests deterministic.
    pub rng: u64,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            ping_key: String::new(),
            ping_in_flight: false,
            ping_next_at: 0,
            session_started_at: 0,
            refresh_mode: None,
            refresh_watching: None,
            refresh_next_at: 0,
            refresh_last_run: 0,
            refresh_in_flight: false,
            poll_active: false,
            poll_next_check_at: 0,
            poll_in_flight: false,
            claim_retries: Vec::new(),
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl Timers {
    /// Uniform in `0..n` (n > 0).
    fn rand_below(&mut self, n: u64) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x % n.max(1)
    }

    /// 20 s ± 2 s.
    pub fn ping_delay(&mut self) -> i64 {
        WATCH_INTERVAL_MS - WATCH_JITTER_MS + self.rand_below(2 * WATCH_JITTER_MS as u64 + 1) as i64
    }

    fn refresh_bounds(settings: &super::state::EngineSettings) -> (i64, i64) {
        let min = MIN_INVENTORY_REFRESH_MS.max(settings.refresh_min_ms);
        (min, min.max(settings.refresh_max_ms))
    }

    /// min + random(max - min), like the hook's `withJitter`.
    pub fn refresh_delay(&mut self, settings: &super::state::EngineSettings) -> i64 {
        let (min, max) = Self::refresh_bounds(settings);
        min + self.rand_below((max - min).max(1) as u64) as i64
    }
}

/// Without progress for this long, the next ping starts a new playback session.
pub const SESSION_RENEW_MS: i64 = 4 * 60_000;

/// Twitch sometimes stops crediting a session while its pings still succeed, e.g.
/// when the user watches another stream in the browser; a new session was credited
/// again. Milliseconds without progress if it is time for one.
fn session_renewal_due(s: &EngineState, now: i64) -> Option<i64> {
    let idle = now - s.stall_tracker.as_ref()?.last_progress_at;
    let due = idle >= SESSION_RENEW_MS && now - s.timers.session_started_at >= SESSION_RENEW_MS;
    due.then_some(idle)
}

fn ping_target(w: &Watching, renew: bool) -> Io {
    Io::WatchPing {
        renew,
        login: w.login.clone().unwrap_or_else(|| w.name.clone()),
        channel_id: w.channel_id.clone().unwrap_or_else(|| w.id.clone()),
        stream_id: w.stream_id.clone(),
    }
}

fn poll_target(w: &Watching) -> Io {
    Io::DropProgress {
        channel_id: w.channel_id.clone().unwrap_or_else(|| w.id.clone()),
    }
}

pub fn timer_effects(
    s: &mut EngineState,
    watching: Option<&Watching>,
    now: i64,
    out: &mut Settled,
) {
    // --- watch ping
    let key = watch_ping_key(watching);
    if key != s.timers.ping_key {
        s.timers.ping_key = key.clone();
        s.watch_stats.ok_pings_since_credit = 0;
        s.timers.ping_next_at = now;
        s.timers.session_started_at = now;
        // A result of the old loop is dropped (the hook's `cancelled`).
        s.timers.ping_in_flight = false;
    }
    if watching.is_none() {
        s.watch_stats.last_ok = 0;
        s.watch_stats.last_error = None;
        s.watch_stats.next_at = 0;
    }
    if let Some(w) = watching {
        if !key.is_empty() && !s.timers.ping_in_flight && now >= s.timers.ping_next_at {
            s.timers.ping_in_flight = true;
            let idle = session_renewal_due(s, now);
            if let Some(idle) = idle {
                s.timers.session_started_at = now;
                out.log("watch: new session", json!({"noProgressMs": idle}));
            }
            out.io.push(ping_target(w, idle.is_some()));
        }
    }

    // --- inventory refresh
    let mode = match (watching, s.is_linked()) {
        (Some(_), _) => Some(RefreshMode::Watching),
        (None, true) => Some(RefreshMode::Idle),
        (None, false) => None,
    };
    if !s.is_linked() {
        s.timers.refresh_last_run = 0;
    }
    if mode != s.timers.refresh_mode || watching != s.timers.refresh_watching.as_ref() {
        s.timers.refresh_mode = mode;
        s.timers.refresh_watching = watching.cloned();
        s.timers.refresh_next_at = if mode.is_some() {
            now + Timers::refresh_bounds(&s.settings).0
        } else {
            0
        };
    }
    if mode.is_some() && !s.timers.refresh_in_flight && now >= s.timers.refresh_next_at {
        s.timers.refresh_in_flight = true;
        s.timers.refresh_last_run = now;
        request_inventory_fetch(s, out);
    }

    // --- drop progress poll
    let poll = watching.filter(|_| s.is_linked());
    match (poll, s.timers.poll_active) {
        (Some(w), false) => {
            s.timers.poll_active = true;
            s.timers.poll_next_check_at = now + DROP_PROGRESS_TICK_MS;
            s.timers.poll_in_flight = true;
            out.io.push(poll_target(w));
        }
        (None, true) => {
            s.timers.poll_active = false;
            s.timers.poll_in_flight = false;
        }
        (Some(w), true) if now >= s.timers.poll_next_check_at => {
            s.timers.poll_next_check_at = now + DROP_PROGRESS_TICK_MS;
            let last = s.last_progress_update_at;
            let stale = last == 0 || now - last >= DROP_PROGRESS_STALL_MS;
            if stale && !s.timers.poll_in_flight {
                s.timers.poll_in_flight = true;
                out.io.push(poll_target(w));
            }
        }
        _ => {}
    }

    // --- PubSub reconcile
    if s.reconciler.take_due(now) {
        request_inventory_fetch(s, out);
    }

    // --- auto-claim retry
    if !s.settings.auto_claim || !s.is_linked() {
        s.timers.claim_retries.clear();
    }
    let due = s.timers.claim_retries.first().is_some_and(|&at| now >= at);
    if due && s.inventory_ready() {
        // One run covers every drop that is due; later ones keep their time.
        s.timers.claim_retries.retain(|&at| at > now);
        out.log("inventory: claim retry", json!({}));
        out.io.push(Io::AutoClaim {
            items: s.inventory_items().to_vec(),
        });
    }
}

/// Remembers the retry time of a failed auto-claim.
pub fn schedule_claim_retry(s: &mut EngineState, at: i64) {
    let retries = &mut s.timers.claim_retries;
    if let Err(i) = retries.binary_search(&at) {
        retries.insert(i, at);
    }
}

/// When the runtime should settle next without new input, after a settle at `now`.
///
/// Only times after `now` count. Some deadlines stay in the state once they have
/// passed (a manual pick, a cooldown, a suppression that holds on): the settle at
/// `now` has seen them, and waking for them again would spin without a pause.
pub fn next_wake(s: &EngineState, d: &Derived, now: i64) -> Option<i64> {
    let t = &s.timers;
    let mut wake: Vec<i64> = Vec::new();
    if !t.ping_key.is_empty() && !t.ping_in_flight {
        wake.push(t.ping_next_at);
    }
    if t.refresh_mode.is_some() && !t.refresh_in_flight {
        wake.push(t.refresh_next_at);
    }
    if t.poll_active {
        wake.push(t.poll_next_check_at);
    }
    wake.extend(s.reconciler.deadline());
    wake.extend(t.claim_retries.first());
    wake.extend(hold_expires_at(&s.suppression));
    wake.extend(next_cooldown_expiry(&s.cooldowns));
    wake.extend(
        s.no_farmable
            .as_ref()
            .map(|m| m.since_at + NO_FARMABLE_DROP_GRACE_MS),
    );
    if let Some(at) = s
        .channels
        .fetched_at
        .filter(|_| !d.display_target_game.is_empty())
    {
        wake.push(at + super::effects::TRACKER_REFRESH_WINDOW_MS);
    }
    wake.extend(s.channels.retry_at);
    if let Some(o) = &s.manual_override {
        wake.push(o.at + super::channels::MANUAL_PRIORITY_OVERRIDE_MS);
    }
    wake.into_iter().filter(|&at| at > now).min()
}
