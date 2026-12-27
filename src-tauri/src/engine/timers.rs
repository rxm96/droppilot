//! Step 3 of the engine loop: the interval/timeout hooks as deadlines.
//! `timer_effects` runs at the end of each effect round and starts work whose
//! deadline passed; `next_wake` tells the runtime when to settle again.
//!
//! - watch ping (`useWatchPing`): immediate ping when the stream changes, then
//!   every 20 s ± 2 s after the previous result;
//! - inventory refresh: scheduled at sign-in, first run after the minimum, then
//!   min..max with jitter. A channel change or a switch between idle and
//!   watching keeps the deadline, so frequent switches cannot push it away;
//! - drop progress poll (`useDropProgressPoll`): baseline poll on watch start,
//!   then a check every 15 s that polls only after 60 s without confirmation;
//! - PubSub reconcile deadline (`PubSubReconciler`);
//! - auto-claim retry: a failed claim runs again when its backoff ends.

use serde_json::json;

use super::effects::{inventory_backing_off, request_inventory_fetch, Io, Settled};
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

    /// `None` while signed out and idle: no refresh is scheduled.
    pub refresh_mode: Option<RefreshMode>,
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

    pub fn refresh_bounds(settings: &super::state::EngineSettings) -> (i64, i64) {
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
    if mode != s.timers.refresh_mode {
        // The schedule starts with the first mode and ends with the last one. A
        // change between idle and watching keeps the deadline: streams end and
        // stall recovery switches often, and a schedule restarted each time
        // would never run.
        match (s.timers.refresh_mode, mode) {
            (None, Some(_)) => {
                s.timers.refresh_next_at = now + Timers::refresh_bounds(&s.settings).0
            }
            (_, None) => s.timers.refresh_next_at = 0,
            _ => {}
        }
        s.timers.refresh_mode = mode;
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
    if s.reconciler.take_due(now) && !inventory_backing_off(s) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::inputs::inventory_fetched;
    use crate::engine::state::{AuthStatus, EngineSettings};
    use crate::twitch::service::InventoryBundle;

    const MINUTE: i64 = 60_000;

    fn signed_in() -> EngineState {
        let mut s = EngineState::new(EngineSettings {
            // No jitter: every refresh is exactly an hour after the last.
            refresh_max_ms: MIN_INVENTORY_REFRESH_MS,
            ..Default::default()
        });
        s.auth = AuthStatus::Ok;
        s
    }

    fn on(channel: &str) -> Watching {
        Watching {
            id: channel.into(),
            name: channel.into(),
            game: "A".into(),
            ..Default::default()
        }
    }

    /// One timer round; true when it asked for the inventory.
    fn tick(s: &mut EngineState, watching: Option<&Watching>, now: i64) -> bool {
        let mut out = Settled::default();
        timer_effects(s, watching, now, &mut out);
        let fetched = out.io.contains(&Io::FetchInventory);
        if fetched {
            let empty = InventoryBundle {
                items: vec![],
                campaigns: vec![],
            };
            inventory_fetched(s, Ok(empty), now, &mut out);
        }
        fetched
    }

    #[test]
    fn a_channel_change_keeps_the_refresh_deadline() {
        let mut s = signed_in();
        assert!(!tick(&mut s, Some(&on("x")), 0));
        assert_eq!(s.timers.refresh_next_at, 60 * MINUTE);
        assert!(!tick(&mut s, Some(&on("y")), 50 * MINUTE));
        assert_eq!(s.timers.refresh_next_at, 60 * MINUTE);
        assert!(!tick(&mut s, Some(&on("y")), 60 * MINUTE - 1));
        assert!(tick(&mut s, Some(&on("y")), 60 * MINUTE));
    }

    #[test]
    fn idle_and_watching_share_one_schedule() {
        let mut s = signed_in();
        assert!(!tick(&mut s, None, 0));
        assert_eq!(s.timers.refresh_next_at, 60 * MINUTE);
        // Starting and stopping a stream in between moves nothing.
        assert!(!tick(&mut s, Some(&on("x")), 20 * MINUTE));
        assert!(!tick(&mut s, None, 40 * MINUTE));
        assert_eq!(s.timers.refresh_next_at, 60 * MINUTE);
        assert!(tick(&mut s, None, 60 * MINUTE));
    }

    #[test]
    fn logout_clears_the_schedule_and_login_starts_a_new_one() {
        let mut s = signed_in();
        tick(&mut s, None, 0);
        s.auth = AuthStatus::Unknown;
        assert!(!tick(&mut s, None, 10 * MINUTE));
        assert_eq!(s.timers.refresh_mode, None);
        assert_eq!(s.timers.refresh_next_at, 0);
        assert!(!tick(&mut s, None, 90 * MINUTE));
        s.auth = AuthStatus::Ok;
        assert!(!tick(&mut s, None, 100 * MINUTE));
        assert_eq!(s.timers.refresh_next_at, 160 * MINUTE);
    }

    #[test]
    fn frequent_channel_changes_do_not_starve_the_refresh() {
        let mut s = signed_in();
        let mut fetches = 0;
        // A new channel every 30 minutes for 3 hours, checked once a minute.
        for minute in 0..=180 {
            let channel = on(&format!("c{}", minute / 30));
            if tick(&mut s, Some(&channel), minute * MINUTE) {
                fetches += 1;
            }
        }
        assert_eq!(fetches, 3);
    }
}
