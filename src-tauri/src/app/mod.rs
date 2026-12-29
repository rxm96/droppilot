//! Phase 4: the app shell around the engine. Owns storage, the Twitch layer and
//! the engine task, and answers the UI's commands (see `commands.rs`). The
//! engine keeps running while the window is closed (tray).

pub mod activity;
pub mod alerts;
pub mod autostart;
pub mod commands;
pub mod login;
pub mod logs;
pub mod power;
pub mod stats;
pub mod texts;
pub mod updates;
pub mod webhook;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{window::Color, AppHandle, Emitter};

use crate::engine::alerts::Alert;
use crate::engine::claim::ClaimEvent;
use crate::engine::commands::Command;
use crate::engine::effects::Notice;
use crate::engine::runtime::{self, EngineHandle, LiveIo};
use crate::engine::state::{AuthStatus, EngineSettings, EngineState};
use crate::storage::{
    JsonStore, ACTIVITY_FILE, SETTINGS_BACKUP_FILE, SETTINGS_FILE, STATS_BACKUP_FILE, STATS_FILE,
};
use crate::twitch::client::{RevalidateResult, TwitchClient};
use crate::twitch::profile::ProfileEnv;
use crate::twitch::service::TwitchService;
use crate::twitch::session::SessionStore;
use crate::twitch::tracker::{ChannelTracker, TrackerOptions};
use crate::twitch::user_pubsub::UserPubSub;

/// Event with the changed top-level parts of the engine snapshot
/// (`snapshot::engine_snapshot`). The whole is ~1.5 MB, nearly all of it the
/// inventory, and sending that for every viewer count made the window sluggish.
pub const SNAPSHOT_EVENT: &str = "engine/snapshot";
/// Event with UI-relevant engine notices (claims, watch minutes).
pub const NOTICE_EVENT: &str = "engine/notice";

pub struct AppState {
    pub dir: PathBuf,
    pub settings: JsonStore,
    pub stats: JsonStore,
    /// The activity history (`activity.rs`).
    pub activity: JsonStore,
    pub sessions: SessionStore,
    pub service: Arc<TwitchService>,
    pub tracker: Arc<ChannelTracker>,
    pub pubsub: Arc<UserPubSub>,
    pub engine: EngineHandle,
    pub snapshot: Arc<Mutex<Value>>,
    /// The code of a running login (`login::PendingCode`), for a window opened meanwhile.
    pub login_code: Mutex<Option<login::LoginCode>>,
    /// Bumped by every login start and every cancel; a login whose number is
    /// stale by the time its code arrives gives up.
    pub login_generation: AtomicU64,
    /// Taken while the session check after an auth error runs (`check_session`).
    pub session_check: OneAtATime,
}

/// A slot for a job that must not run twice at once.
#[derive(Default)]
pub struct OneAtATime(Arc<AtomicBool>);

/// Holds the slot of a [`OneAtATime`]; dropping it frees the slot, also when
/// the job panics.
pub struct Running(Arc<AtomicBool>);

impl OneAtATime {
    /// The slot, or `None` while an earlier job still holds it.
    pub fn start(&self) -> Option<Running> {
        let free = !self.0.swap(true, Ordering::SeqCst);
        free.then(|| Running(self.0.clone()))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Data directory: `DROPPILOT_DATA_DIR` (tests on a copy), else the app's own.
pub fn data_dir(app_data_dir: PathBuf) -> PathBuf {
    std::env::var("DROPPILOT_DATA_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or(app_data_dir)
}

/// `--dp-bg-app` of the two themes in `src/renderer/app.css`.
pub const DARK_BACKGROUND: Color = Color(0x0a, 0x0b, 0x0d, 0xff);
const LIGHT_BACKGROUND: Color = Color(0xfa, 0xfa, 0xf9, 0xff);

/// What the window shows before the page draws: the theme's own background.
pub fn window_background(settings: &JsonStore) -> Color {
    background_for_theme(&settings.load().unwrap_or(Value::Null))
}

fn background_for_theme(settings: &Value) -> Color {
    match settings["theme"].as_str() {
        Some("light") => LIGHT_BACKGROUND,
        _ => DARK_BACKGROUND,
    }
}

/// The engine's part of `settings.json`.
pub fn engine_settings(store: &JsonStore) -> EngineSettings {
    EngineSettings::from_settings_json(&store.load().unwrap_or(Value::Null))
}

/// Builds the Twitch layer and starts the engine. Must run inside the tokio runtime.
pub fn start(app: AppHandle, dir: &Path) -> AppState {
    let _ = std::fs::create_dir_all(dir);
    let settings = JsonStore::new(dir, SETTINGS_FILE, Some(SETTINGS_BACKUP_FILE));
    let stats = JsonStore::new(dir, STATS_FILE, Some(STATS_BACKUP_FILE));
    let sessions = SessionStore::new(dir);
    let client = TwitchClient::new(sessions.clone(), ProfileEnv::from_env());
    let service = Arc::new(TwitchService::new(client));
    let tracker = ChannelTracker::new(service.clone(), TrackerOptions::default());
    let pubsub = UserPubSub::start(
        sessions.clone(),
        service.client().http().clone(),
        Default::default(),
    );

    let live = LiveIo {
        service: service.clone(),
        tracker: Some(tracker.clone()),
    };
    let sources = live.sources(Some(&pubsub));
    let (engine, mut updates) = runtime::spawn(
        EngineState::new(engine_settings(&settings)),
        Arc::new(live),
        sources,
        runtime::system_clock(),
    );
    if sessions
        .load()
        .is_some_and(|s| !s.access_token.trim().is_empty())
    {
        engine.send(Command::SetAuth(AuthStatus::Ok));
    }

    let snapshot = Arc::new(Mutex::new(Value::Null));
    let state = AppState {
        dir: dir.to_path_buf(),
        settings,
        stats,
        activity: JsonStore::new(dir, ACTIVITY_FILE, None),
        sessions,
        service,
        tracker,
        pubsub,
        engine,
        snapshot: snapshot.clone(),
        login_code: Mutex::new(None),
        login_generation: AtomicU64::new(0),
        session_check: OneAtATime::default(),
    };

    let handle = app.clone();
    let log_dir = logs::log_dir(dir);
    tokio::spawn(async move {
        while let Some(update) = updates.recv().await {
            if !update.logs.is_empty() {
                let now = now_ms();
                let mut lines = String::new();
                for log in &update.logs {
                    let _ = handle.emit(logs::MAIN_LOG_EVENT, logs::main_log_payload(log));
                    lines.push_str(&logs::format_line(now, log));
                }
                let _ = logs::append(&log_dir, &lines, logs::MAX_BYTES);
            }
            if let Some(snap) = update.snapshot {
                // Stored before it is sent: a window that loads the whole state now
                // must not miss what this event says.
                let patch = {
                    let mut last = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    let patch = changed_parts(&last, &snap);
                    *last = snap;
                    patch
                };
                if patch.as_object().is_some_and(|p| !p.is_empty()) {
                    let _ = handle.emit(SNAPSHOT_EVENT, &patch);
                }
            }
            for notice in &update.notices {
                handle_notice(&handle, notice);
            }
            let events: Vec<_> = update
                .notices
                .iter()
                .filter_map(activity::event_of)
                .collect();
            if !events.is_empty() {
                record_activity(&handle, events);
            }
        }
    });
    state
}

/// The top-level keys of `next` whose value differs from `last` (all of them when
/// nothing was sent yet).
fn changed_parts(last: &Value, next: &Value) -> Value {
    let Some(next) = next.as_object() else {
        return Value::Null;
    };
    next.iter()
        .filter(|(key, value)| last.get(key.as_str()) != Some(value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Stats and auth follow-ups of engine notices (`useWatchPing`, `useDropClaimAlerts`,
/// `handleAuthError`). The window, when open, also gets the notice for alerts.
/// Nothing here waits for the network: the caller is the one loop that passes
/// snapshots, log lines and watch minutes on.
fn handle_notice(app: &AppHandle, notice: &Notice) {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let ui = match notice {
        Notice::WatchMinute { game } => {
            bump_stats(
                &state,
                &stats::StatsDelta {
                    minutes: Some(1.0),
                    last_game: Some(game.clone()),
                    ..Default::default()
                },
            );
            Some(json!({"kind": "watch-minute", "game": game}))
        }
        Notice::Claim(ClaimEvent::Claimed(item)) => {
            bump_stats(
                &state,
                &stats::StatsDelta {
                    claims: Some(1.0),
                    last_drop_title: Some(item.title.clone()),
                    last_game: Some(item.game.clone()),
                    ..Default::default()
                },
            );
            alerts::send(
                app,
                &Alert::DropClaimed {
                    title: item.title.clone(),
                    game: item.game.clone(),
                },
            );
            Some(json!({"kind": "drop-claimed", "title": item.title, "game": item.game}))
        }
        Notice::Claim(ClaimEvent::Status(status)) => {
            Some(json!({"kind": "claim-status", "status": status}))
        }
        Notice::Alert(alert) => {
            alerts::send(app, alert);
            None
        }
        Notice::AuthError(message) => {
            // Auth errors come in bursts; one check answers them all.
            if let Some(running) = state.session_check.start() {
                let app = app.clone();
                let message = message.clone();
                tokio::spawn(async move {
                    check_session(&app, &message).await;
                    drop(running);
                });
            }
            None
        }
        _ => None,
    };
    if let Some(payload) = ui {
        let _ = app.emit(NOTICE_EVENT, payload);
    }
}

/// Asks Twitch whether the session still holds after an auth error, signs out
/// if it does not, and tells the window. Can take as long as the HTTP timeouts.
async fn check_session(app: &AppHandle, message: &str) {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let result = state.service.client().revalidate_session().await;
    let logged_out = result.is_fatal();
    if logged_out {
        sign_out(&state);
        if result.is_expired() {
            // In the tray there is no window to get the event below.
            alerts::send(app, &alerts::session_expired());
        }
    } else if result.ok() {
        state.pubsub.notify_session_changed();
        if matches!(result, RevalidateResult::Refreshed { .. }) {
            // The request that failed works with the new token: no need to
            // wait for the engine's retry.
            state.engine.send(Command::RefreshInventory);
        }
    } else {
        logs::note("auth", format!("session kept, validate failed: {result:?}"));
    }
    let _ = app.emit(
        NOTICE_EVENT,
        json!({"kind": "auth-error", "message": message, "loggedOut": logged_out}),
    );
}

/// Adds the events to the history and tells the window about each new entry.
/// The file write runs off the async workers.
fn record_activity(app: &AppHandle, events: Vec<activity::Event>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let state = app.state::<AppState>();
        let mut added = Vec::new();
        let _ = state.activity.mutate(|stored| {
            // Signed out (sign_out clears the session first): record nothing,
            // so the next account does not see this one's events.
            state.sessions.load()?;
            let mut list = activity::parse(stored.as_ref());
            let now = now_ms();
            added = events
                .into_iter()
                .filter_map(|event| activity::push(&mut list, event, now))
                .collect();
            serde_json::to_value(&list).ok()
        });
        for entry in &added {
            let _ = app.emit(activity::ACTIVITY_EVENT, entry);
        }
    });
}

/// Forgets the Twitch session (logout, or a session Twitch no longer accepts).
pub fn sign_out(state: &AppState) {
    let _ = state.sessions.clear();
    // Another account must not see this one's history.
    let _ = state.activity.clear();
    state.service.reset_user_state();
    state.pubsub.notify_session_changed();
    state.engine.send(Command::SetAuth(AuthStatus::Unknown));
}

pub fn bump_stats(state: &AppState, delta: &stats::StatsDelta) -> Value {
    let now = now_ms();
    state
        .stats
        .mutate(|cur| {
            Some(stats::bump(
                stats::parse_stats(cur.as_ref(), now),
                delta,
                now,
            ))
        })
        .ok()
        .flatten()
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_parts_are_sent() {
        let a = json!({"inventory": {"items": [1, 2]}, "watching": null, "n": 1});
        let b = json!({"inventory": {"items": [1, 2]}, "watching": {"id": "x"}, "n": 1});
        assert_eq!(changed_parts(&Value::Null, &a), a);
        assert_eq!(changed_parts(&a, &b), json!({"watching": {"id": "x"}}));
        assert_eq!(changed_parts(&b, &a), json!({"watching": null}));
        assert_eq!(changed_parts(&a, &a), json!({}));
    }

    #[test]
    fn a_second_session_check_does_not_start_while_one_runs() {
        let slot = OneAtATime::default();
        let first = slot.start();
        assert!(first.is_some());
        assert!(slot.start().is_none());
        assert!(slot.start().is_none());
        // Done (or panicked): the next auth error gets its own check.
        drop(first);
        let next = slot.start();
        assert!(next.is_some());
        assert!(slot.start().is_none());
    }

    #[test]
    fn window_background_follows_the_theme() {
        let of = |v: Value| background_for_theme(&v);
        assert_eq!(of(json!({"theme": "light"})), LIGHT_BACKGROUND);
        assert_eq!(of(json!({"theme": "dark"})), DARK_BACKGROUND);
        assert_eq!(of(json!({"theme": null})), DARK_BACKGROUND);
        assert_eq!(of(Value::Null), DARK_BACKGROUND);
    }
}
