//! Step 4 of the engine loop: the tokio task that owns the `EngineState`.
//!
//! It feeds every input (UI commands, network results, tracker diffs, PubSub
//! events) into the pure engine, settles it, runs the `Io` the engine asks for
//! and sleeps until the next timer deadline. All network work goes through the
//! `EngineIo` trait, so tests can drive the loop with fake data and paused time.
//! The app starts it in `app::start`.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::sync::{broadcast, mpsc};

use super::alerts::AlertTracker;
use super::channels::{merge_viewer_live_diff, ChannelAllowlist};
use super::claim::{
    auto_claim_from_inventory, claim_from_drop_claim_event, ClaimEvent, ClaimPayload,
};
use super::commands::{apply_command, Command};
use super::effects::{settle, EngineLog, Io, Notice, Settled};
use super::inputs::{
    channels_diff_pushed, channels_fetched, claim_events, drop_progress_polled, inventory_fetched,
    user_pubsub_event, watch_ping_done,
};
use super::state::{derive, EngineState};
use super::timers::next_wake;
#[cfg(test)]
use super::Watching;
use crate::twitch::errors::TwitchResult;
use crate::twitch::service::{
    ChannelInfo, ClaimResult, DropProgress, InventoryBundle, TwitchService,
};
use crate::twitch::tracker::{ChannelTracker, DiffEvent, DiffReason};
use crate::twitch::user_pubsub::{UserPubSub, UserPubSubEvent};
use crate::twitch::utils::ChannelFilters;

/// The network side of the engine.
pub trait EngineIo: Send + Sync + 'static {
    fn fetch_inventory(&self) -> BoxFuture<'_, TwitchResult<InventoryBundle>>;
    /// `allowlist`: the channels the target's drops are restricted to, if any.
    fn fetch_channels(
        &self,
        game: String,
        allowlist: Option<ChannelAllowlist>,
    ) -> BoxFuture<'_, TwitchResult<Vec<ChannelInfo>>>;
    fn clear_tracker(&self);
    fn watch_ping(&self, login: String, renew: bool) -> BoxFuture<'_, TwitchResult<()>>;
    fn drop_progress(&self, channel_id: String) -> BoxFuture<'_, Option<DropProgress>>;
    fn claim(&self, payload: ClaimPayload) -> BoxFuture<'_, TwitchResult<ClaimResult>>;
}

/// Milliseconds since the Unix epoch (a clock tests can replace).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The real wall clock. It follows clock changes and time spent in sleep,
/// which matters for campaign start and end times.
pub fn system_clock() -> Clock {
    Arc::new(|| chrono::Utc::now().timestamp_millis())
}

/// Wall clock that follows tokio's clock, so tests with paused time can skip ahead.
#[cfg(test)]
pub fn tokio_clock() -> Clock {
    let start = tokio::time::Instant::now();
    let base = chrono::Utc::now().timestamp_millis();
    Arc::new(move || base + start.elapsed().as_millis() as i64)
}

#[derive(Debug)]
pub enum Input {
    Command(Command),
    /// Nothing changes; the engine settles once more and reports (used when a
    /// window opens and needs a fresh snapshot).
    Refresh,
    InventoryFetched(TwitchResult<InventoryBundle>),
    ChannelsFetched {
        game: String,
        request_id: u64,
        result: TwitchResult<Vec<ChannelInfo>>,
    },
    WatchPingDone {
        key: String,
        result: TwitchResult<()>,
    },
    DropProgressPolled {
        channel_id: String,
        progress: Option<DropProgress>,
    },
    ClaimEvents(Vec<ClaimEvent>),
}

/// A small view of the state after each settle, for the tests.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub struct EngineView {
    pub watching: Option<Watching>,
    pub target_game: String,
    pub auto_select_enabled: bool,
    pub inventory_ready: bool,
}

#[derive(Debug, Clone)]
pub struct EngineUpdate {
    #[cfg(test)]
    pub view: EngineView,
    /// Full UI state (`snapshot::engine_snapshot`), only while a window wants
    /// it (`EngineHandle::set_snapshots`). It is ~1.5 MB of JSON with the full
    /// inventory, so building it on every step in the tray cost most of the
    /// app's memory.
    pub snapshot: Option<serde_json::Value>,
    pub notices: Vec<Notice>,
    pub logs: Vec<EngineLog>,
}

/// Handle to the running engine task. Dropping it stops the task.
pub struct EngineHandle {
    tx: mpsc::UnboundedSender<Input>,
    snapshots: Arc<AtomicBool>,
}

impl EngineHandle {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(Input::Command(cmd));
    }

    /// Whether updates carry the UI snapshot. Turning it on reports one at once.
    pub fn set_snapshots(&self, on: bool) {
        let was = self.snapshots.swap(on, Ordering::Relaxed);
        if on && !was {
            let _ = self.tx.send(Input::Refresh);
        }
    }
}

/// Live event sources; `None` where there is none (tests, logged out).
#[derive(Default)]
pub struct Sources {
    pub diffs: Option<broadcast::Receiver<DiffEvent>>,
    pub pubsub: Option<broadcast::Receiver<UserPubSubEvent>>,
}

/// Starts the engine task. Must be called inside a tokio runtime.
pub fn spawn(
    state: EngineState,
    io: Arc<dyn EngineIo>,
    sources: Sources,
    clock: Clock,
) -> (EngineHandle, mpsc::UnboundedReceiver<EngineUpdate>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let (updates_tx, updates) = mpsc::unbounded_channel();
    let snapshots = Arc::new(AtomicBool::new(true));
    let runner = Runner {
        alerts: AlertTracker::default(),
        snapshots: snapshots.clone(),
        state,
        io,
        clock,
        results: tx.downgrade(),
        updates: updates_tx,
    };
    tokio::spawn(runner.run(rx, sources));
    (EngineHandle { tx, snapshots }, updates)
}

struct Runner {
    state: EngineState,
    alerts: AlertTracker,
    io: Arc<dyn EngineIo>,
    clock: Clock,
    /// Weak, so the task ends once the handle is dropped even with requests in flight.
    results: mpsc::WeakUnboundedSender<Input>,
    updates: mpsc::UnboundedSender<EngineUpdate>,
    snapshots: Arc<AtomicBool>,
}

/// Next item of an optional broadcast source; pends forever when there is none.
async fn recv_opt<T: Clone>(rx: &mut Option<broadcast::Receiver<T>>) -> T {
    loop {
        let Some(r) = rx.as_mut() else {
            return std::future::pending().await;
        };
        match r.recv().await {
            Ok(v) => return v,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => *rx = None,
        }
    }
}

/// How long an open window may lag behind the viewer counts.
const VIEWERS_REFRESH_MS: i64 = 1_000;

impl Runner {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Input>, mut sources: Sources) {
        let mut pending = Settled::default();
        'steps: loop {
            let mut wake = self.step((self.clock)(), std::mem::take(&mut pending));
            // Viewer counts change every few hundred milliseconds and decide nothing
            // by themselves. They are collected and applied with the next step, which
            // only an open window asks for early.
            let mut viewers: Option<DiffEvent> = None;
            loop {
                let now = (self.clock)();
                let sleep = wake.map(|at| Duration::from_millis((at - now).max(0) as u64));
                tokio::select! {
                    input = rx.recv() => {
                        let Some(input) = input else { break 'steps };
                        self.apply_viewers(viewers.take());
                        self.apply(input, (self.clock)(), &mut pending);
                        break;
                    }
                    diff = recv_opt(&mut sources.diffs) => {
                        if diff.reason == DiffReason::Viewers {
                            if viewers.is_none() && self.snapshots.load(Ordering::Relaxed) {
                                let refresh = (self.clock)() + VIEWERS_REFRESH_MS;
                                wake = Some(wake.map_or(refresh, |at| at.min(refresh)));
                            }
                            viewers = Some(merge_viewer_live_diff(viewers.as_ref(), &diff));
                            continue;
                        }
                        self.apply_viewers(viewers.take());
                        channels_diff_pushed(&mut self.state, &diff, (self.clock)());
                        break;
                    }
                    ev = recv_opt(&mut sources.pubsub) => {
                        self.apply_viewers(viewers.take());
                        user_pubsub_event(&mut self.state, &ev, (self.clock)(), &mut pending);
                        break;
                    }
                    _ = tokio::time::sleep(sleep.unwrap_or_default()), if sleep.is_some() => {
                        self.apply_viewers(viewers.take());
                        break;
                    }
                }
            }
        }
    }

    fn apply_viewers(&mut self, diff: Option<DiffEvent>) {
        if let Some(diff) = diff {
            channels_diff_pushed(&mut self.state, &diff, (self.clock)());
        }
    }

    fn apply(&mut self, input: Input, now: i64, out: &mut Settled) {
        let s = &mut self.state;
        match input {
            Input::Command(cmd) => apply_command(s, cmd, now, out),
            Input::Refresh => {}
            Input::InventoryFetched(result) => inventory_fetched(s, result, now, out),
            Input::ChannelsFetched {
                game,
                request_id,
                result,
            } => channels_fetched(s, &game, request_id, result, now, out),
            Input::WatchPingDone { key, result } => watch_ping_done(s, &key, result, now, out),
            Input::DropProgressPolled {
                channel_id,
                progress,
            } => drop_progress_polled(s, &channel_id, progress, now, out),
            Input::ClaimEvents(events) => claim_events(s, events, out),
        }
    }

    /// Settles the engine, runs its Io and reports what changed. Returns when the
    /// next timer is due.
    fn step(&mut self, now: i64, mut out: Settled) -> Option<i64> {
        let settled = settle(&mut self.state, now);
        out.io.extend(settled.io);
        out.notices.extend(settled.notices);
        out.logs.extend(settled.logs);
        for io in out.io.drain(..) {
            self.dispatch(io, now);
        }
        let d = derive(&self.state, now);
        let alerts = self.alerts.observe(&self.state, &d);
        out.notices.extend(alerts.into_iter().map(Notice::Alert));
        let snapshot = self
            .snapshots
            .load(Ordering::Relaxed)
            .then(|| super::snapshot::engine_snapshot(&self.state, &d));
        let wake = next_wake(&self.state, &d, now);
        let _ = self.updates.send(EngineUpdate {
            snapshot,
            #[cfg(test)]
            view: EngineView {
                watching: self.state.watching.clone(),
                target_game: d.display_target_game,
                auto_select_enabled: self.state.auto_select_enabled,
                inventory_ready: self.state.inventory_ready(),
            },
            notices: out.notices,
            logs: out.logs,
        });
        wake
    }

    /// Runs `fut` in the background and feeds its result back as an input.
    fn background<F>(&self, fut: F)
    where
        F: Future<Output = Input> + Send + 'static,
    {
        let results = self.results.clone();
        tokio::spawn(async move {
            let input = fut.await;
            if let Some(tx) = results.upgrade() {
                let _ = tx.send(input);
            }
        });
    }

    fn dispatch(&self, io: Io, now: i64) {
        let net = self.io.clone();
        match io {
            Io::FetchInventory => {
                self.background(async move { Input::InventoryFetched(net.fetch_inventory().await) })
            }
            Io::FetchChannels {
                game,
                request_id,
                allowlist,
                ..
            } => self.background(async move {
                let result = net.fetch_channels(game.clone(), allowlist).await;
                Input::ChannelsFetched {
                    game,
                    request_id,
                    result,
                }
            }),
            Io::ClearTracker => net.clear_tracker(),
            Io::WatchPing { login, renew, .. } => {
                let key = self.state.timers.ping_key.clone();
                self.background(async move {
                    let result = net.watch_ping(login, renew).await;
                    Input::WatchPingDone { key, result }
                })
            }
            Io::DropProgress { channel_id } => self.background(async move {
                let progress = net.drop_progress(channel_id.clone()).await;
                Input::DropProgressPolled {
                    channel_id,
                    progress,
                }
            }),
            Io::AutoClaim { items } => {
                let engine = self.state.claim_engine.clone();
                let clock = self.clock.clone();
                self.background(async move {
                    let claim = |p| net.claim(p);
                    let events =
                        auto_claim_from_inventory(&engine, &items, now, || clock(), claim).await;
                    Input::ClaimEvents(events)
                })
            }
            Io::ClaimFromEvent { event, item } => {
                let engine = self.state.claim_engine.clone();
                let clock = self.clock.clone();
                self.background(async move {
                    let claim = |p| net.claim(p);
                    let events = claim_from_drop_claim_event(
                        &engine,
                        &event,
                        item.as_deref(),
                        now,
                        || clock(),
                        claim,
                    )
                    .await;
                    Input::ClaimEvents(events)
                })
            }
        }
    }
}

/// `EngineIo` backed by the real Twitch layer.
pub struct LiveIo {
    pub service: Arc<TwitchService>,
    pub tracker: Option<Arc<ChannelTracker>>,
}

impl LiveIo {
    /// Event sources of the live tracker and the user PubSub.
    pub fn sources(&self, pubsub: Option<&UserPubSub>) -> Sources {
        Sources {
            diffs: self.tracker.as_ref().map(|t| t.subscribe()),
            pubsub: pubsub.map(|p| p.subscribe()),
        }
    }
}

impl EngineIo for LiveIo {
    fn fetch_inventory(&self) -> BoxFuture<'_, TwitchResult<InventoryBundle>> {
        Box::pin(self.service.inventory_bundle())
    }

    fn fetch_channels(
        &self,
        game: String,
        allowlist: Option<ChannelAllowlist>,
    ) -> BoxFuture<'_, TwitchResult<Vec<ChannelInfo>>> {
        Box::pin(async move {
            let allowed = allowlist.map_or_else(ChannelFilters::default, |l| ChannelFilters {
                ids: l.ids,
                logins: l.logins,
            });
            match &self.tracker {
                Some(t) => t.channels_for_game(&game, &allowed).await,
                None => self.service.channels_for_game(&game, &allowed).await,
            }
        })
    }

    fn clear_tracker(&self) {
        if let Some(t) = &self.tracker {
            t.clear_tracked_channels();
        }
    }

    fn watch_ping(&self, login: String, renew: bool) -> BoxFuture<'_, TwitchResult<()>> {
        Box::pin(async move { self.service.send_watch_ping(&login, renew).await })
    }

    fn drop_progress(&self, channel_id: String) -> BoxFuture<'_, Option<DropProgress>> {
        Box::pin(async move { self.service.drop_progress(&channel_id).await })
    }

    fn claim(&self, p: ClaimPayload) -> BoxFuture<'_, TwitchResult<ClaimResult>> {
        Box::pin(async move {
            self.service
                .claim_drop(
                    p.drop_instance_id.as_deref(),
                    p.drop_id.as_deref(),
                    p.campaign_id.as_deref(),
                )
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::alerts::Alert;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::state::{AuthStatus, EngineSettings};
    use crate::twitch::errors::{codes, TwitchError};
    use crate::twitch::tracker::DiffSource;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakeIo {
        inventory_calls: AtomicUsize,
        channel_calls: AtomicUsize,
        pings: AtomicUsize,
        polls: AtomicUsize,
        renewals: AtomicUsize,
        /// Pings fail and every inventory after the first has one drop more.
        troubled: bool,
        /// The first inventory request fails.
        offline_at_start: bool,
        /// Every channel request fails.
        channels_fail: bool,
    }

    impl EngineIo for FakeIo {
        fn fetch_inventory(&self) -> BoxFuture<'_, TwitchResult<InventoryBundle>> {
            let refetch = self.inventory_calls.fetch_add(1, Ordering::SeqCst) > 0;
            if self.offline_at_start && !refetch {
                return Box::pin(async { Err(TwitchError::Other("no network".into())) });
            }
            let ids = if self.troubled && refetch {
                &["a", "b"][..]
            } else {
                &["a"]
            };
            Box::pin(async move {
                Ok(InventoryBundle {
                    items: ids
                        .iter()
                        .map(|id| {
                            raw_item(json!({"id": id, "game": "A", "title": id,
                                "requiredMinutes": 60, "earnedMinutes": 10, "status": "progress",
                                "linked": true, "campaignId": format!("c-{id}")}))
                        })
                        .collect(),
                    campaigns: vec![],
                })
            })
        }

        fn fetch_channels(
            &self,
            game: String,
            _allowlist: Option<ChannelAllowlist>,
        ) -> BoxFuture<'_, TwitchResult<Vec<ChannelInfo>>> {
            self.channel_calls.fetch_add(1, Ordering::SeqCst);
            if self.channels_fail {
                return Box::pin(async { Err(TwitchError::Other("no network".into())) });
            }
            Box::pin(async move {
                Ok(vec![ChannelInfo {
                    id: "x".into(),
                    login: "x".into(),
                    display_name: "X".into(),
                    game,
                    ..Default::default()
                }])
            })
        }

        fn clear_tracker(&self) {}

        fn watch_ping(&self, _login: String, renew: bool) -> BoxFuture<'_, TwitchResult<()>> {
            if renew {
                self.renewals.fetch_add(1, Ordering::SeqCst);
            }
            self.pings.fetch_add(1, Ordering::SeqCst);
            let troubled = self.troubled;
            Box::pin(async move {
                if troubled {
                    return Err(TwitchError::service(codes::WATCH_OFFLINE, "offline"));
                }
                Ok(())
            })
        }

        fn drop_progress(&self, _channel_id: String) -> BoxFuture<'_, Option<DropProgress>> {
            self.polls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        }

        fn claim(&self, _p: ClaimPayload) -> BoxFuture<'_, TwitchResult<ClaimResult>> {
            Box::pin(async {
                Ok(ClaimResult {
                    ok: true,
                    status: "ELIGIBLE_FOR_ALL".into(),
                    claim_id: "c".into(),
                    needs_account_link: false,
                })
            })
        }
    }

    async fn wait_for(
        updates: &mut mpsc::UnboundedReceiver<EngineUpdate>,
        pred: impl Fn(&EngineUpdate) -> bool,
    ) -> EngineUpdate {
        loop {
            let u = updates.recv().await.expect("engine stopped");
            if pred(&u) {
                return u;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn login_to_watching_and_pinging() {
        let io = Arc::new(FakeIo::default());
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io.clone(),
            Sources::default(),
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        let u = wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        assert_eq!(u.view.watching.unwrap().id, "x");
        assert_eq!(u.view.target_game, "A");
        assert_eq!(io.inventory_calls.load(Ordering::SeqCst), 1);
        assert_eq!(io.channel_calls.load(Ordering::SeqCst), 1);

        // One minute later: about three pings (every 18-22 s) and progress polls ran.
        tokio::time::sleep(Duration::from_secs(61)).await;
        tokio::task::yield_now().await;
        let pings = io.pings.load(Ordering::SeqCst);
        assert!((3..=5).contains(&pings), "pings: {pings}");
        assert!(io.polls.load(Ordering::SeqCst) >= 1);
    }

    #[tokio::test(start_paused = true)]
    async fn alerts_come_without_a_window() {
        let io = Arc::new(FakeIo {
            troubled: true,
            ..Default::default()
        });
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io,
            Sources::default(),
            tokio_clock(),
        );
        handle.set_snapshots(false);
        handle.send(Command::SetAuth(AuthStatus::Ok));
        let has = |alert: Alert| {
            move |u: &EngineUpdate| u.notices.contains(&Notice::Alert(alert.clone()))
        };
        let offline = Alert::WatchError {
            code: Some(codes::WATCH_OFFLINE),
            message: "offline".into(),
        };
        let u = wait_for(&mut updates, has(offline)).await;
        assert!(u.snapshot.is_none());
        handle.send(Command::RefreshInventory);
        let new_drop = Alert::NewDrops {
            count: 1,
            games: vec!["A".into()],
        };
        wait_for(&mut updates, has(new_drop)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn viewer_counts_wait_for_the_next_step() {
        let (diffs, rx) = broadcast::channel(64);
        let sources = Sources {
            diffs: Some(rx),
            pubsub: None,
        };
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            Arc::new(FakeIo::default()),
            sources,
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        let viewers = |n: i64| {
            let channel =
                json!({"id": "x", "login": "x", "displayName": "X", "game": "A", "viewers": n});
            DiffEvent {
                game: "A".into(),
                at: chrono::Utc::now().timestamp_millis(),
                source: DiffSource::Ws,
                reason: DiffReason::Viewers,
                added: vec![],
                removed_ids: vec![],
                updated: vec![serde_json::from_value(channel).unwrap()],
            }
        };
        let shown = |u: &EngineUpdate| {
            u.snapshot.as_ref().unwrap()["channels"]["channels"][0]["viewers"].as_i64()
        };

        // Open window: many changes, one update, about a second later, with the last count.
        tokio::time::sleep(Duration::from_secs(5)).await;
        while updates.try_recv().is_ok() {}
        let start = tokio::time::Instant::now();
        for n in 1..=30 {
            diffs.send(viewers(n)).unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let u = wait_for(&mut updates, |_| true).await;
        assert_eq!(shown(&u), Some(30));
        assert!((900..=1_100).contains(&start.elapsed().as_millis()));

        // Tray: nothing until something else needs a step, then they are not lost.
        handle.set_snapshots(false);
        tokio::time::sleep(Duration::from_millis(10)).await;
        while updates.try_recv().is_ok() {}
        diffs.send(viewers(31)).unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(updates.try_recv().is_err());
        handle.set_snapshots(true);
        let u = wait_for(&mut updates, |u| u.snapshot.is_some()).await;
        assert_eq!(shown(&u), Some(31));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_first_inventory_is_retried_soon() {
        let io = Arc::new(FakeIo {
            offline_at_start: true,
            ..Default::default()
        });
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io,
            Sources::default(),
            tokio_clock(),
        );
        let start = tokio::time::Instant::now();
        handle.send(Command::SetAuth(AuthStatus::Ok));
        wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        assert!((119..=125).contains(&start.elapsed().as_secs()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failing_channel_list_is_retried_with_pauses() {
        let io = Arc::new(FakeIo {
            channels_fail: true,
            ..Default::default()
        });
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io.clone(),
            Sources::default(),
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        let end = tokio::time::sleep(Duration::from_secs(600));
        tokio::pin!(end);
        let mut steps = 0;
        loop {
            tokio::select! {
                _ = &mut end => break,
                _ = updates.recv() => steps += 1,
            }
            assert!(steps < 300, "the loop does not sleep");
        }
        // tries at 0, 15 s, 45 s, 105 s, 225 s and 465 s
        assert_eq!(io.channel_calls.load(Ordering::SeqCst), 6);
    }

    #[tokio::test(start_paused = true)]
    async fn the_watch_session_is_renewed_while_nothing_counts() {
        let io = Arc::new(FakeIo::default());
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io.clone(),
            Sources::default(),
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        let renewals = || io.renewals.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(235)).await;
        assert_eq!(renewals(), 0);
        tokio::time::sleep(Duration::from_secs(35)).await;
        assert_eq!(renewals(), 1);
        tokio::time::sleep(Duration::from_secs(180)).await;
        assert_eq!(renewals(), 1);
        tokio::time::sleep(Duration::from_secs(90)).await;
        assert_eq!(renewals(), 2);
    }

    /// A deadline that stays in the state after it passed must not keep the loop busy.
    #[tokio::test(start_paused = true)]
    async fn the_loop_sleeps_after_a_manual_pick() {
        let io = Arc::new(FakeIo::default());
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io.clone(),
            Sources::default(),
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        let first = wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        let w = first.view.watching.unwrap();
        handle.send(Command::PickChannel(Box::new(ChannelInfo {
            id: w.id.clone(),
            login: w.login.clone().unwrap_or_default(),
            display_name: w.name.clone(),
            game: w.game.clone(),
            ..Default::default()
        })));
        let end = tokio::time::sleep(Duration::from_secs(600));
        tokio::pin!(end);
        let mut steps = 0;
        loop {
            tokio::select! {
                _ = &mut end => break,
                _ = updates.recv() => steps += 1,
            }
            // pings every 20 s, their answers, polls and refreshes: a few per minute
            assert!(steps < 300, "the loop does not sleep");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn pause_stops_pinging() {
        let io = Arc::new(FakeIo::default());
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io.clone(),
            Sources::default(),
            tokio_clock(),
        );
        handle.send(Command::SetAuth(AuthStatus::Ok));
        wait_for(&mut updates, |u| u.view.watching.is_some()).await;
        handle.send(Command::Pause);
        wait_for(&mut updates, |u| u.view.watching.is_none()).await;
        tokio::task::yield_now().await;
        let before = io.pings.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(io.pings.load(Ordering::SeqCst), before);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_handle_stops_the_task() {
        let io = Arc::new(FakeIo::default());
        let (handle, mut updates) = spawn(
            EngineState::new(EngineSettings::default()),
            io,
            Sources::default(),
            tokio_clock(),
        );
        drop(handle);
        while updates.recv().await.is_some() {}
    }
}

/// Runs the whole engine headless against Twitch with a real login, to compare
/// with the Electron app's logs on Windows. Works on a temp copy of
/// `session.json` and reads `settings.json` read-only. Auto-claim is off unless
/// `DROPPILOT_PROBE_CLAIM=1`. Runs `DROPPILOT_PROBE_SECS` (default 180) seconds
/// and prints what the engine does, no tokens:
/// `DROPPILOT_LEGACY_DIR=%APPDATA%\droppilot cargo test engine_probe -- --ignored --nocapture`
#[cfg(test)]
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn engine_probe() {
    use crate::engine::state::{AuthStatus, EngineSettings};
    use crate::twitch::{client, profile, session, tracker, user_pubsub};

    let legacy = std::path::PathBuf::from(
        std::env::var("DROPPILOT_LEGACY_DIR").expect("set DROPPILOT_LEGACY_DIR"),
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        legacy.join(crate::storage::SESSION_FILE),
        dir.path().join(crate::storage::SESSION_FILE),
    )
    .unwrap();
    let settings_json = std::fs::read_to_string(legacy.join(crate::storage::SETTINGS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(serde_json::Value::Null);
    let mut settings = EngineSettings::from_settings_json(&settings_json);
    settings.auto_claim = std::env::var("DROPPILOT_PROBE_CLAIM").as_deref() == Ok("1");
    println!(
        "settings: {} priority games, obey={}, autoClaim={}",
        settings.priority_games.len(),
        settings.obey_priority,
        settings.auto_claim
    );
    let secs: u64 = std::env::var("DROPPILOT_PROBE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(180);

    let sessions = session::SessionStore::new(dir.path());
    let client = client::TwitchClient::new(sessions.clone(), profile::ProfileEnv::from_env());
    println!("revalidate: {:?}", client.revalidate_session().await);
    let service = Arc::new(TwitchService::new(client));
    let live = LiveIo {
        tracker: Some(tracker::ChannelTracker::new(
            service.clone(),
            tracker::TrackerOptions::default(),
        )),
        service,
    };
    let pubsub =
        user_pubsub::UserPubSub::start(sessions, reqwest::Client::new(), Default::default());
    let sources = live.sources(Some(&pubsub));
    let (handle, mut updates) = spawn(
        EngineState::new(settings),
        Arc::new(live),
        sources,
        tokio_clock(),
    );
    // Like the app in the tray (no window, no snapshots), to measure CPU and memory.
    if std::env::var("DROPPILOT_PROBE_TRAY").as_deref() == Ok("1") {
        handle.set_snapshots(false);
    }
    handle.send(Command::SetAuth(AuthStatus::Ok));

    let started = std::time::Instant::now();
    let deadline = tokio::time::sleep(Duration::from_secs(secs));
    tokio::pin!(deadline);
    let mut last_view: Option<EngineView> = None;
    let mut last_mem = 0u64;
    let mut updates_seen = 0u64;
    loop {
        tokio::select! {
            _ = &mut deadline => break,
            u = updates.recv() => {
                let Some(u) = u else { break };
                let t = started.elapsed().as_secs();
                updates_seen += 1;
                if t >= last_mem + 15 {
                    last_mem = t;
                    let (live, peak) = crate::memstat::mb();
                    let snap = u.snapshot.as_ref().and_then(|v| serde_json::to_string(v).ok()).map_or(0, |s| s.len());
                    println!("[{t:>4}s] mem heap_live={live}MB heap_peak={peak}MB snapshot={}KB updates={updates_seen}", snap / 1024);
                }
                if last_view.as_ref() != Some(&u.view) {
                    println!(
                        "[{t:>4}s] target={:?} watching={:?} autoSelect={} inventory={}",
                        u.view.target_game,
                        u.view.watching.as_ref().map(|w| (&w.name, &w.game)),
                        u.view.auto_select_enabled,
                        u.view.inventory_ready
                    );
                    last_view = Some(u.view);
                }
                for log in &u.logs {
                    println!("[{t:>4}s] log {}: {}", log.message, log.data);
                }
                for n in &u.notices {
                    println!("[{t:>4}s] notice {n:?}");
                }
            }
        }
    }
    let s = pubsub.status();
    println!(
        "user pubsub: {:?}, listening={}",
        s.connection_state, s.listening
    );
}
