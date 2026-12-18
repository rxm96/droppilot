//! Step 4 of the engine loop: what the UI (and the app shell) can ask the engine
//! to do. Ports the handlers of `useAppModel`, `useWatchingActions` and the
//! auth/login effects of `useInventory` / `useAppBootstrap`.

use super::channels::{pick_auto_select_channel, ManualWatchOverride};
use super::effects::{
    clear_watching, request_inventory_fetch, set_watching_from_channel, Io, Settled,
};
use super::inventory::InventoryState;
use super::policy::remove_cooldown;
use super::state::{derive, AuthStatus, EngineSettings, EngineState};
use super::watch_engine::{reduce, WatchEngineEvent};
use super::watch_session::{update_auth_error_tracker, AUTH_ERROR_WINDOW_MS};
use crate::twitch::service::ChannelInfo;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// The login state changed (from the auth layer).
    SetAuth(AuthStatus),
    UpdateSettings(EngineSettings),
    /// Start watching a channel by hand (also the "resume" path).
    StartWatching(Box<ChannelInfo>),
    /// Autopilot pause: stop and hold the target for a while.
    Pause,
    /// Autopilot resume: back to the last channel while it is live, else auto-select.
    Resume,
    /// "Switch channel" popover pick.
    PickChannel(Box<ChannelInfo>),
    /// Drop the manual pick and go back to the channel auto-select would choose.
    ReturnToAuto,
    SetChannelPickerOpen(bool),
    RefreshInventory {
        force_loading: bool,
    },
    ClaimNow,
    /// A request failed with an auth error (`handleAuthError`'s engine part; the
    /// shell revalidates the session and may log out).
    AuthError,
    /// The tracker switched between live and polling mode.
    SetTrackerPolling(bool),
}

/// `startWatching` + `handleStartWatching`.
fn start_watching(s: &mut EngineState, channel: &ChannelInfo, now: i64) {
    remove_cooldown(&mut s.cooldowns, &channel.game);
    s.suppression = reduce(
        &s.suppression,
        &WatchEngineEvent::WatchManualStart {
            watching_game: channel.game.clone(),
        },
    );
    s.auto_select_enabled = true;
    s.manual_override = Some(ManualWatchOverride {
        at: now,
        game: channel.game.clone(),
    });
    set_watching_from_channel(s, channel, now);
}

/// `stopWatching`: autopilot off, watching cleared.
fn stop_watching(s: &mut EngineState, now: i64) {
    s.auto_select_enabled = false;
    clear_watching(s, now);
}

pub fn apply_command(s: &mut EngineState, cmd: Command, now: i64, out: &mut Settled) {
    match cmd {
        Command::SetAuth(status) => {
            let was_linked = s.is_linked();
            s.auth = status;
            // useAppBootstrap: autopilot follows the setting on every auth change.
            s.auto_select_enabled = s.settings.auto_select;
            if !s.is_linked() {
                // useInventory: logged out -> idle inventory; the claim engine forgets.
                s.inventory = InventoryState::Idle;
                s.inventory_fetched_at = None;
                s.campaigns.clear();
                s.claim_engine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .reset();
                s.reconciler.reset();
            } else if !was_linked {
                request_inventory_fetch(s, true, out);
            }
        }
        Command::UpdateSettings(settings) => {
            if settings.auto_select != s.settings.auto_select {
                s.auto_select_enabled = settings.auto_select;
            }
            s.settings = settings;
        }
        Command::StartWatching(channel) => start_watching(s, &channel, now),
        Command::Pause => {
            s.manual_pick_channel_id = None;
            stop_watching(s, now);
            s.suppression = reduce(
                &s.suppression,
                &WatchEngineEvent::WatchStop {
                    active_target_game: s.active_target_game.clone(),
                    at: now,
                },
            );
        }
        Command::Resume => {
            s.manual_pick_channel_id = None;
            let resume = s.last_watched.as_ref().and_then(|(id, login)| {
                s.channels
                    .channels
                    .iter()
                    .find(|c| {
                        c.id == *id
                            || (!login.is_empty() && c.login.trim().to_lowercase() == *login)
                    })
                    .cloned()
            });
            if let Some(channel) = resume {
                start_watching(s, &channel, now);
                return;
            }
            s.auto_select_enabled = true;
            if !s.active_target_game.is_empty() {
                s.suppression = reduce(
                    &s.suppression,
                    &WatchEngineEvent::WatchManualStart {
                        watching_game: s.active_target_game.clone(),
                    },
                );
            }
        }
        Command::PickChannel(channel) => {
            s.manual_pick_channel_id = Some(channel.id.clone());
            s.channel_picker_open = false;
            start_watching(s, &channel, now);
        }
        Command::ReturnToAuto => {
            s.manual_pick_channel_id = None;
            s.manual_override = None;
            s.channel_picker_open = false;
            let d = derive(s, now);
            let auto = pick_auto_select_channel(&s.channels.channels, d.channel_allowlist.as_ref())
                .cloned();
            if let Some(channel) = auto {
                if s.watching.as_ref().map(|w| w.id.as_str()) != Some(channel.id.as_str()) {
                    set_watching_from_channel(s, &channel, now);
                }
            }
        }
        Command::SetChannelPickerOpen(open) => s.channel_picker_open = open,
        // A fetch that already runs brings the same data.
        Command::RefreshInventory { force_loading } => {
            if !s.inventory_fetch_in_flight {
                request_inventory_fetch(s, force_loading, out)
            }
        }
        Command::ClaimNow => {
            if let InventoryState::Ready { items } = &s.inventory {
                out.io.push(Io::AutoClaim {
                    items: items.clone(),
                });
            }
        }
        Command::AuthError => {
            if !s.is_linked() {
                return;
            }
            stop_watching(s, now);
            s.auth_errors = update_auth_error_tracker(s.auth_errors, now, AUTH_ERROR_WINDOW_MS);
        }
        Command::SetTrackerPolling(polling) => s.tracker_polling = polling,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::effects::settle;
    use crate::engine::rules::test_support::raw_item;
    use serde_json::json;

    fn channel(id: &str, game: &str) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            login: id.into(),
            display_name: id.into(),
            game: game.into(),
            ..Default::default()
        }
    }

    fn engine() -> EngineState {
        let mut s = EngineState::new(EngineSettings::default());
        s.auth = AuthStatus::Ok;
        s.inventory = InventoryState::Ready {
            items: vec![raw_item(
                json!({"id": "a", "game": "A", "title": "a", "requiredMinutes": 60,
                "earnedMinutes": 10, "status": "progress", "linked": true}),
            )],
        };
        s.channels.channels = vec![channel("x", "A"), channel("y", "A")];
        s.channels.game = "A".into();
        s.channels.fetched_at = Some(0);
        s
    }

    /// Settle and answer the channel fetch the engine asks for, like the runtime.
    fn settle_with_channels(s: &mut EngineState, now: i64) {
        let settled = settle(s, now);
        for io in settled.io {
            if let Io::FetchChannels {
                game, request_id, ..
            } = io
            {
                let mut out = Settled::default();
                crate::engine::inputs::channels_fetched(
                    s,
                    &game,
                    request_id,
                    Ok(vec![channel("x", &game), channel("y", &game)]),
                    now,
                    &mut out,
                );
                settle(s, now);
            }
        }
    }

    #[test]
    fn pause_then_resume_returns_to_the_last_channel() {
        let mut s = engine();
        settle_with_channels(&mut s, 0);
        assert_eq!(s.watching.as_ref().unwrap().id, "x", "auto-select picks x");
        let mut out = Settled::default();
        apply_command(
            &mut s,
            Command::PickChannel(Box::new(channel("y", "A"))),
            0,
            &mut out,
        );
        settle(&mut s, 0);
        assert_eq!(s.watching.as_ref().unwrap().id, "y");
        assert_eq!(s.manual_pick_channel_id.as_deref(), Some("y"));

        apply_command(&mut s, Command::Pause, 1_000, &mut out);
        settle(&mut s, 1_000);
        assert!(s.watching.is_none() && !s.auto_select_enabled);
        settle(&mut s, 60_000);
        assert!(s.watching.is_none(), "paused stays paused");

        apply_command(&mut s, Command::Resume, 70_000, &mut out);
        settle(&mut s, 70_000);
        assert_eq!(s.watching.as_ref().unwrap().id, "y");
        assert!(s.auto_select_enabled);
    }

    #[test]
    fn logout_resets_inventory_and_login_fetches() {
        let mut s = engine();
        let mut out = Settled::default();
        apply_command(&mut s, Command::SetAuth(AuthStatus::Unknown), 0, &mut out);
        assert_eq!(s.inventory, InventoryState::Idle);
        settle(&mut s, 0);
        assert!(s.watching.is_none());
        apply_command(&mut s, Command::SetAuth(AuthStatus::Ok), 1, &mut out);
        assert!(out.io.contains(&Io::FetchInventory {
            force_loading: true
        }));
    }

    #[test]
    fn auto_select_follows_the_setting() {
        let mut s = engine();
        let mut out = Settled::default();
        let mut settings = s.settings.clone();
        settings.auto_select = false;
        apply_command(&mut s, Command::UpdateSettings(settings), 0, &mut out);
        assert!(!s.auto_select_enabled);
        apply_command(&mut s, Command::Resume, 1, &mut out);
        assert!(s.auto_select_enabled, "resume turns it back on");
        apply_command(&mut s, Command::SetAuth(AuthStatus::Ok), 2, &mut out);
        assert!(
            !s.auto_select_enabled,
            "a new login follows the setting again"
        );
    }

    #[test]
    fn return_to_auto_moves_to_the_auto_pick() {
        let mut s = engine();
        let mut out = Settled::default();
        apply_command(
            &mut s,
            Command::PickChannel(Box::new(channel("y", "A"))),
            0,
            &mut out,
        );
        apply_command(&mut s, Command::ReturnToAuto, 1, &mut out);
        assert_eq!(s.watching.as_ref().unwrap().id, "x");
        assert!(s.manual_override.is_none());
    }
}
