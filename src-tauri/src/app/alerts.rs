//! Sends the engine's alerts as Windows notifications and to the webhook, by
//! the user's settings (port of `useSmartAlerts.ts`, `alertRouting.ts` and
//! `discordPayload.ts`). Runs in the app, so it works without a window.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use super::{now_ms, webhook, AppState};
use crate::engine::alerts::Alert;
use crate::twitch::errors::codes;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;

/// When each alert key was last sent, per channel.
#[derive(Default)]
pub struct AlertState {
    os: Mutex<SentLog>,
    webhook: Mutex<SentLog>,
}

#[derive(Default)]
struct SentLog(HashMap<String, i64>);

impl SentLog {
    /// True (and noted) when `key` was not sent within `window_ms`.
    fn pass(&mut self, key: &str, window_ms: i64, now: i64) -> bool {
        if self.0.get(key).is_some_and(|last| now - last < window_ms) {
            return false;
        }
        // No window is longer than a day.
        self.0.retain(|_, last| now - *last < DAY_MS);
        self.0.insert(key.to_string(), now);
        true
    }
}

fn pass(log: &Mutex<SentLog>, key: &str, window_ms: i64) -> bool {
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .pass(key, window_ms, now_ms())
}

/// Setting suffix, webhook default, embed color, time without repeats.
struct Kind {
    setting: &'static str,
    webhook_default: bool,
    color: u32,
    window_ms: i64,
}

fn kind(alert: &Alert) -> Kind {
    let (setting, webhook_default, color, window_ms) = match alert {
        Alert::DropClaimed { .. } => ("DropClaimed", true, 0x2ecc71, MINUTE_MS),
        Alert::WatchError { .. } => ("WatchError", true, 0xe74c3c, 10 * MINUTE_MS),
        Alert::DropEndingSoon { .. } => ("DropEndingSoon", false, 0xe67e22, DAY_MS),
        Alert::AutoSwitch { .. } => ("AutoSwitch", false, 0x3498db, MINUTE_MS / 2),
        Alert::NewDrops { .. } => ("NewDrops", false, 0x8b5cf6, MINUTE_MS / 2),
    };
    Kind {
        setting,
        webhook_default,
        color,
        window_ms,
    }
}

fn key(alert: &Alert) -> String {
    match alert {
        Alert::DropClaimed { title, game } => format!("drop-claimed:{title}:{game}"),
        Alert::DropEndingSoon { id, .. } => format!("drop-ending:{id}"),
        Alert::WatchError { code, message } => {
            format!("watch-error:{}", code.unwrap_or(message))
        }
        Alert::AutoSwitch { at, .. } => format!("auto-switch:{at}"),
        Alert::NewDrops { count, games } => format!("new-drops:{}:{count}", games.join("|")),
    }
}

#[derive(Debug, PartialEq)]
struct Targets {
    os: bool,
    webhook: Option<String>,
}

/// Where the alert goes, with the defaults of `settingsSchema.ts`.
fn route(alert: &Alert, settings: &Value, focused: bool) -> Targets {
    let flag = |key: &str, default: bool| settings[key].as_bool().unwrap_or(default);
    let kind = kind(alert);
    if let Alert::DropEndingSoon {
        remaining_minutes, ..
    } = alert
    {
        let minutes = settings["alertsDropEndingMinutes"].as_f64().unwrap_or(5.0);
        if *remaining_minutes > minutes.round().clamp(1.0, 60.0) {
            return Targets {
                os: false,
                webhook: None,
            };
        }
    }
    let url = settings["webhookUrl"].as_str().unwrap_or("").trim();
    let webhook = flag("webhookEnabled", false)
        && !url.is_empty()
        && flag(&format!("webhook{}", kind.setting), kind.webhook_default);
    Targets {
        os: flag("alertsEnabled", true)
            && flag(&format!("alerts{}", kind.setting), true)
            && (flag("alertsNotifyWhileFocused", false) || !focused),
        webhook: webhook.then(|| url.to_string()),
    }
}

/// Not a code of the Twitch layer: the UI never gets it.
const SESSION_EXPIRED: &str = "auth.session_expired";

/// Twitch no longer accepts the session, and the app signed out: nothing is farmed
/// until the user signs in again. The engine cannot report this itself, it only
/// forwards auth errors and the app asks Twitch. Sent as a watch error, so it follows
/// that switch, goes to the webhook too and is not repeated within its window.
pub fn session_expired() -> Alert {
    Alert::WatchError {
        code: Some(SESSION_EXPIRED),
        message: "Twitch session expired".into(),
    }
}

/// `language` setting; the schema default is German.
pub fn is_german(settings: &Value) -> bool {
    settings["language"].as_str() != Some("en")
}

/// Same texts as `alerts.*`, `error.*` and `overview.needsYou.session.*` in `i18n.tsx`.
fn text(alert: &Alert, de: bool) -> (&'static str, String) {
    let pick = |german: &'static str, english: &'static str| if de { german } else { english };
    match alert {
        Alert::WatchError {
            code: Some(SESSION_EXPIRED),
            ..
        } => (
            pick(
                "Deine Twitch-Sitzung ist abgelaufen",
                "Your Twitch session expired",
            ),
            pick(
                "Bis du dich neu anmeldest, wird nichts gefarmt.",
                "Nothing is farmed until you sign in again.",
            )
            .to_string(),
        ),
        Alert::DropClaimed { title, game } => (
            pick("Drop eingelöst", "Drop claimed"),
            format!("{title} ({game})"),
        ),
        Alert::DropEndingSoon {
            title,
            remaining_minutes,
            ..
        } => (
            pick("Drop fast fertig", "Drop almost done"),
            format!(
                "{title} in {} {}",
                remaining_minutes.round().max(1.0),
                pick("Min", "min")
            ),
        ),
        Alert::WatchError { code, message } => {
            let known = match *code {
                Some(codes::WATCH_OFFLINE) => pick("Stream ist offline", "Stream is offline"),
                Some(codes::WATCH_MISSING_LOGIN) => {
                    pick("Streamer-Login fehlt", "Missing streamer login")
                }
                Some(codes::WATCH_MISSING_IDS) => {
                    pick("Stream-IDs fehlen", "Missing stream identifiers")
                }
                Some(codes::WATCH_PING_FAILED) => {
                    pick("Watch-Ping fehlgeschlagen", "Watch ping failed")
                }
                Some(codes::GQL_FAILED) => pick("Twitch-API-Fehler", "Twitch API error"),
                _ => message,
            };
            (
                pick("Watch-Ping Fehler", "Watch ping error"),
                known.to_string(),
            )
        }
        Alert::AutoSwitch { from, to, .. } => {
            let unknown = pick("Unbekannter Stream", "Unknown stream");
            (
                pick("Stream gewechselt", "Auto-switched stream"),
                format!("{} -> {to}", from.as_deref().unwrap_or(unknown)),
            )
        }
        Alert::NewDrops { count, games } => {
            let label = match games.as_slice() {
                [] => pick("mehrere Games", "multiple games").to_string(),
                [a] => a.clone(),
                [a, b] => format!("{a}, {b}"),
                [a, b, rest @ ..] => format!("{a}, {b} +{}", rest.len()),
            };
            (
                pick("Neue Drops verfügbar", "New drops available"),
                if de {
                    format!("{count} neue Drops für {label}")
                } else {
                    format!("{count} new drops for {label}")
                },
            )
        }
    }
}

fn discord_body(title: &str, body: &str, color: u32, timestamp: &str) -> Value {
    let mut embed = json!({"title": title, "color": color, "timestamp": timestamp});
    if !body.is_empty() {
        embed["description"] = json!(body);
    }
    json!({"username": "DropPilot", "embeds": [embed]})
}

pub fn show(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

fn settings(app: &AppHandle) -> Value {
    app.state::<AppState>()
        .settings
        .load()
        .unwrap_or(Value::Null)
}

pub fn send(app: &AppHandle, alert: &Alert) {
    let settings = settings(app);
    let focused = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(false));
    let targets = route(alert, &settings, focused);
    let (key, kind) = (key(alert), kind(alert));
    let (title, body) = text(alert, is_german(&settings));
    let sent = app.state::<AlertState>();
    if targets.os && pass(&sent.os, &key, kind.window_ms) {
        if let Err(err) = show(app, title, &body) {
            super::logs::note("alerts", format!("notification failed: {err}"));
        }
    }
    if let Some(url) = targets.webhook {
        if pass(&sent.webhook, &key, kind.window_ms) {
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let payload = discord_body(title, &body, kind.color, &now);
            tauri::async_runtime::spawn(async move {
                let result = webhook::send(&url, &payload).await;
                if result["ok"] != json!(true) {
                    // The error text carries no URL (`webhook::send`).
                    super::logs::note("alerts", format!("webhook failed: {}", result["error"]));
                }
            });
        }
    }
}

/// Updates are announced whatever the alert switches say, as in the Electron app.
pub fn announce_update(app: &AppHandle, version: &str, downloaded: bool) {
    let (title, body) = update_text(version, downloaded, is_german(&settings(app)));
    if let Err(err) = show(app, title, &body) {
        super::logs::note("alerts", format!("notification failed: {err}"));
    }
}

fn update_text(version: &str, downloaded: bool, de: bool) -> (&'static str, String) {
    match (downloaded, de) {
        (false, true) => (
            "Update verfügbar",
            format!("DropPilot {version} kann geladen werden."),
        ),
        (false, false) => (
            "Update available",
            format!("DropPilot {version} is ready to download."),
        ),
        (true, true) => (
            "Update bereit",
            format!("Starte DropPilot neu, um {version} zu installieren."),
        ),
        (true, false) => (
            "Update ready",
            format!("Restart DropPilot to install {version}."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claimed() -> Alert {
        Alert::DropClaimed {
            title: "Hat".into(),
            game: "Rust".into(),
        }
    }

    fn ending(remaining_minutes: f64) -> Alert {
        Alert::DropEndingSoon {
            id: "a".into(),
            title: "Hat".into(),
            remaining_minutes,
        }
    }

    #[test]
    fn notifies_by_default_unless_the_window_is_focused() {
        assert!(route(&claimed(), &Value::Null, false).os);
        assert!(!route(&claimed(), &Value::Null, true).os);
        let always = json!({"alertsNotifyWhileFocused": true});
        assert!(route(&claimed(), &always, true).os);
    }

    #[test]
    fn the_switches_turn_notifications_off() {
        assert!(!route(&claimed(), &json!({"alertsEnabled": false}), false).os);
        assert!(!route(&claimed(), &json!({"alertsDropClaimed": false}), false).os);
        assert!(route(&claimed(), &json!({"alertsNewDrops": false}), false).os);
    }

    #[test]
    fn the_webhook_is_independent_of_focus_and_the_alert_switch() {
        let on =
            json!({"webhookEnabled": true, "webhookUrl": "https://x.y/z", "alertsEnabled": false});
        let expected = Targets {
            os: false,
            webhook: Some("https://x.y/z".into()),
        };
        assert_eq!(route(&claimed(), &on, true), expected);
        // Off by default for the chatty kinds.
        assert_eq!(route(&ending(1.0), &on, true).webhook, None);
        let off = json!({"webhookEnabled": false, "webhookUrl": "https://x.y/z"});
        assert_eq!(route(&claimed(), &off, false).webhook, None);
        let no_url = json!({"webhookEnabled": true});
        assert_eq!(route(&claimed(), &no_url, false).webhook, None);
    }

    #[test]
    fn ending_soon_waits_for_the_configured_minutes() {
        assert!(!route(&ending(5.1), &Value::Null, false).os);
        assert!(route(&ending(5.0), &Value::Null, false).os);
        let early = json!({"alertsDropEndingMinutes": 15});
        assert!(route(&ending(14.0), &early, false).os);
    }

    #[test]
    fn repeats_within_the_window_are_dropped() {
        let mut log = SentLog::default();
        assert!(log.pass("a", 100, 1_000));
        assert!(!log.pass("a", 100, 1_099));
        assert!(log.pass("b", 100, 1_099));
        assert!(log.pass("a", 100, 1_100));
        assert!(log.pass("c", 100, 1_100 + DAY_MS));
        assert_eq!(log.0.len(), 1);
    }

    #[test]
    fn texts_follow_the_language() {
        let expected = ("Drop fast fertig", "Hat in 1 Min".to_string());
        assert_eq!(text(&ending(0.4), true), expected);
        assert_eq!(text(&ending(0.4), false).0, "Drop almost done");
        let offline = Alert::WatchError {
            code: Some(codes::WATCH_OFFLINE),
            message: "raw".into(),
        };
        assert_eq!(text(&offline, true).1, "Stream ist offline");
        assert_eq!(text(&offline, false).1, "Stream is offline");
        let other = Alert::WatchError {
            code: None,
            message: "raw".into(),
        };
        assert_eq!(text(&other, true).1, "raw");
        let games = |n: usize| Alert::NewDrops {
            count: 7,
            games: (0..n).map(|i| format!("G{i}")).collect(),
        };
        assert_eq!(text(&games(4), true).1, "7 neue Drops für G0, G1 +2");
        assert_eq!(text(&games(0), false).1, "7 new drops for multiple games");
    }

    #[test]
    fn an_expired_session_is_told_like_a_watch_error() {
        let alert = session_expired();
        // Windows notification by default, and the webhook once it is set up.
        assert!(route(&alert, &Value::Null, false).os);
        assert!(!route(&alert, &json!({"alertsWatchError": false}), false).os);
        let hook = json!({"webhookEnabled": true, "webhookUrl": "https://x.y/z"});
        assert!(route(&alert, &hook, false).webhook.is_some());
        // A burst of auth errors is one notification.
        let mut log = SentLog::default();
        assert!(log.pass(&key(&alert), kind(&alert).window_ms, 0));
        assert!(!log.pass(&key(&session_expired()), kind(&alert).window_ms, MINUTE_MS));
        assert_eq!(
            text(&alert, false),
            (
                "Your Twitch session expired",
                "Nothing is farmed until you sign in again.".to_string()
            )
        );
        assert_eq!(
            text(&alert, true),
            (
                "Deine Twitch-Sitzung ist abgelaufen",
                "Bis du dich neu anmeldest, wird nichts gefarmt.".to_string()
            )
        );
    }

    #[test]
    fn discord_gets_one_colored_embed() {
        assert_eq!(
            discord_body("T", "B", 0x2ecc71, "2026-12-16T00:00:00.000Z"),
            json!({"username": "DropPilot", "embeds": [{"title": "T", "description": "B",
                "color": 3066993, "timestamp": "2026-12-16T00:00:00.000Z"}]})
        );
    }
}
