//! Tauri commands behind `window.electronAPI` (see
//! `src/renderer/shared/platform/tauriBridge.ts`). Names are the Electron IPC
//! channels in snake_case; answers keep the Electron shapes.

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

use super::{bump_stats, engine_settings, now_ms, stats, AppState};
use crate::engine::commands::Command;
use crate::engine::state::AuthStatus;
use crate::twitch::errors::TwitchError;
use crate::twitch::service::ChannelInfo;
use crate::twitch::user_pubsub::EventKind;

/// `toIpcErrorResponse`.
pub fn ipc_error(err: &TwitchError) -> Value {
    match err {
        TwitchError::Auth { message, status } => {
            json!({"error": "auth", "message": message, "status": status})
        }
        TwitchError::Service { code, message } => {
            json!({"error": "twitch", "code": code, "message": message})
        }
        TwitchError::Other(message) => json!({"error": "unknown", "message": message}),
    }
}

/// What the UI can ask the engine to do.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UiCommand {
    StartWatching { channel: Box<ChannelInfo> },
    Pause,
    Resume,
    PickChannel { channel: Box<ChannelInfo> },
    ReturnToAuto,
    SetChannelPickerOpen { open: bool },
    RefreshInventory { force_loading: bool },
    ClaimNow,
}

impl From<UiCommand> for Command {
    fn from(c: UiCommand) -> Self {
        match c {
            UiCommand::StartWatching { channel } => Command::StartWatching(channel),
            UiCommand::Pause => Command::Pause,
            UiCommand::Resume => Command::Resume,
            UiCommand::PickChannel { channel } => Command::PickChannel(channel),
            UiCommand::ReturnToAuto => Command::ReturnToAuto,
            UiCommand::SetChannelPickerOpen { open } => Command::SetChannelPickerOpen(open),
            UiCommand::RefreshInventory { force_loading } => {
                Command::RefreshInventory { force_loading }
            }
            UiCommand::ClaimNow => Command::ClaimNow,
        }
    }
}

// --- engine -----------------------------------------------------------------

#[tauri::command]
pub fn engine_command(state: State<'_, AppState>, payload: UiCommand) {
    state.engine.send(payload.into());
}

#[tauri::command]
pub fn engine_snapshot(state: State<'_, AppState>) -> Value {
    state
        .snapshot
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

// --- settings (normalized in the renderer with settingsSchema.ts) ----------

#[tauri::command]
pub fn settings_read(state: State<'_, AppState>) -> Value {
    state.settings.load().unwrap_or(Value::Null)
}

#[tauri::command]
pub fn settings_write(state: State<'_, AppState>, settings: Value) -> Result<(), String> {
    state.settings.save(&settings).map_err(|e| e.to_string())?;
    if let Err(err) = super::autostart::apply(super::autostart::wants_autostart(&settings)) {
        eprintln!("[autostart] {err}");
    }
    state
        .engine
        .send(Command::UpdateSettings(engine_settings(&state.settings)));
    Ok(())
}

// --- stats ------------------------------------------------------------------

#[tauri::command]
pub fn stats_get(state: State<'_, AppState>) -> Value {
    stats::parse_stats(state.stats.load().as_ref(), now_ms())
}

#[tauri::command]
pub fn stats_save(state: State<'_, AppState>, payload: Value) -> Result<Value, String> {
    let now = now_ms();
    state
        .stats
        .mutate(|cur| Some(stats::save_patch(cur.unwrap_or(Value::Null), &payload, now)))
        .map(|v| v.unwrap_or(Value::Null))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn stats_bump(state: State<'_, AppState>, payload: stats::StatsDelta) -> Value {
    bump_stats(&state, &payload)
}

#[tauri::command]
pub fn stats_reset(state: State<'_, AppState>) -> Result<Value, String> {
    let next = stats::reset(now_ms());
    state.stats.save(&next).map_err(|e| e.to_string())?;
    Ok(next)
}

// --- auth -------------------------------------------------------------------

#[tauri::command]
pub fn auth_session(state: State<'_, AppState>) -> Value {
    state
        .sessions
        .load()
        .map(|s| serde_json::to_value(s).unwrap_or(Value::Null))
        .unwrap_or(Value::Null)
}

#[tauri::command]
pub async fn auth_revalidate(state: State<'_, AppState>) -> Result<Value, String> {
    let result = state.service.client().revalidate_session().await;
    let refreshed = matches!(
        result,
        crate::twitch::client::RevalidateResult::Refreshed { .. }
    );
    if refreshed {
        state.pubsub.notify_session_changed();
    }
    let mut v = serde_json::to_value(&result).map_err(|e| e.to_string())?;
    if let Value::Object(map) = &mut v {
        map.insert("ok".into(), json!(result.ok()));
    }
    Ok(v)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoutOptions {
    #[serde(default)]
    pub forget_web_login: bool,
}

#[tauri::command]
pub async fn auth_login(app: AppHandle) -> Result<Value, String> {
    super::login::login(&app).await
}

#[tauri::command]
pub fn auth_logout(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: Option<LogoutOptions>,
) -> bool {
    if payload.is_some_and(|o| o.forget_web_login) {
        super::login::forget_web_login(&app);
    }
    let _ = state.sessions.clear();
    state.service.reset_user_state();
    state.pubsub.notify_session_changed();
    state.engine.send(Command::SetAuth(AuthStatus::Unknown));
    true
}

// --- twitch (read-only views; the engine does the rest) ---------------------

#[tauri::command]
pub async fn twitch_profile(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(match state.service.profile().await {
        Ok(user) => serde_json::to_value(user).unwrap_or(Value::Null),
        Err(err) => ipc_error(&err),
    })
}

#[tauri::command]
pub fn twitch_tracker_status(state: State<'_, AppState>) -> Value {
    serde_json::to_value(state.tracker.status()).unwrap_or(Value::Null)
}

#[tauri::command]
pub fn twitch_user_pub_sub_status(state: State<'_, AppState>) -> Value {
    serde_json::to_value(state.pubsub.status()).unwrap_or(Value::Null)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugPubSubPayload {
    kind: String,
    drop_id: Option<String>,
    current_progress_min: Option<f64>,
    required_progress_min: Option<f64>,
}

/// Debug view's fake PubSub event. Like Electron, release builds refuse it
/// unless `DROPPILOT_DEBUG_PUBSUB=1`.
#[tauri::command]
pub fn twitch_debug_emit_user_pub_sub_event(
    state: State<'_, AppState>,
    payload: DebugPubSubPayload,
) -> Value {
    if !cfg!(debug_assertions) && std::env::var("DROPPILOT_DEBUG_PUBSUB").as_deref() != Ok("1") {
        return json!({"ok": false, "message": "Debug PubSub emit disabled"});
    }
    let Some(kind) = debug_event_kind(&payload.kind) else {
        return json!({"ok": false, "message": "Invalid debug event kind"});
    };
    let event = state.pubsub.emit_debug_event(
        kind,
        payload.drop_id,
        payload.current_progress_min,
        payload.required_progress_min,
    );
    json!({"ok": true, "event": event})
}

fn debug_event_kind(kind: &str) -> Option<EventKind> {
    match kind {
        "drop-progress" => Some(EventKind::DropProgress),
        "drop-claim" => Some(EventKind::DropClaim),
        "notification" => Some(EventKind::Notification),
        _ => None,
    }
}

// --- app --------------------------------------------------------------------

#[tauri::command]
pub fn app_get_version(app: AppHandle) -> Value {
    json!({"version": app.package_info().version.to_string()})
}

#[tauri::command]
pub fn app_is_maximized(window: tauri::WebviewWindow) -> Value {
    json!({"ok": true, "isMaximized": window.is_maximized().unwrap_or(false)})
}

#[derive(Debug, Deserialize)]
pub struct WindowControl {
    pub action: String,
}

/// `closeToTray` / `minimizeToTray` from settings.json (schema defaults).
fn tray_flags(state: &AppState) -> (bool, bool) {
    let v = state.settings.load().unwrap_or(Value::Null);
    let flag = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
    (flag("closeToTray", true), flag("minimizeToTray", false))
}

#[tauri::command]
pub fn app_window_control(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    payload: WindowControl,
) -> Value {
    let (close_to_tray, minimize_to_tray) = tray_flags(&state);
    // Going to the tray destroys the webview (no hidden window eating RAM).
    let result = match payload.action.as_str() {
        "minimize" if minimize_to_tray => window.destroy(),
        "minimize" => window.minimize(),
        "maximize" => window.maximize(),
        "restore" => window.unmaximize(),
        "close" if !close_to_tray => {
            app.exit(0);
            Ok(())
        }
        "close" | "hide-to-tray" => window.destroy(),
        other => return json!({"ok": false, "message": format!("unknown action {other}")}),
    };
    json!({"ok": result.is_ok()})
}

/// The UI has rendered: show the window `open_main` created hidden.
#[tauri::command]
pub fn app_ui_ready(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

/// Opens http(s) links in the default browser.
#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    let parsed = url::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only http(s) links".into());
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", parsed.as_str()]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(parsed.as_str());
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(parsed.as_str());
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn webhook_send(url: String, body: Value) -> Value {
    super::webhook::send(&url, &body).await
}

#[derive(serde::Deserialize)]
pub struct NotifyPayload {
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: Option<String>,
}

/// The settings page's test notification; real alerts come from `alerts.rs`.
#[tauri::command]
pub fn app_notify(app: AppHandle, payload: NotifyPayload) -> Value {
    if payload.title.is_empty() {
        return json!({"ok": false, "message": "Missing title"});
    }
    match super::alerts::show(&app, &payload.title, payload.body.as_deref().unwrap_or("")) {
        Ok(()) => json!({"ok": true}),
        Err(message) => json!({"ok": false, "message": message}),
    }
}

/// Brings the main window back (from the tray) or creates it.
pub fn focus_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_pubsub_payload_parses_from_the_debug_view() {
        let p: DebugPubSubPayload = serde_json::from_value(json!({
            "kind": "drop-progress",
            "dropId": "d1",
            "dropInstanceId": "i1",
            "currentProgressMin": 5,
            "requiredProgressMin": 60
        }))
        .unwrap();
        assert_eq!(debug_event_kind(&p.kind), Some(EventKind::DropProgress));
        assert_eq!(p.drop_id.as_deref(), Some("d1"));
        assert_eq!(p.required_progress_min, Some(60.0));
        assert_eq!(debug_event_kind("bogus"), None);
    }

    #[test]
    fn ui_commands_parse_from_the_renderer_shape() {
        let c: UiCommand = serde_json::from_value(json!({"type": "pause"})).unwrap();
        assert_eq!(c, UiCommand::Pause);
        let c: UiCommand =
            serde_json::from_value(json!({"type": "refreshInventory", "forceLoading": true}))
                .unwrap();
        assert_eq!(
            c,
            UiCommand::RefreshInventory {
                force_loading: true
            }
        );
        let c: UiCommand = serde_json::from_value(json!({"type": "pickChannel",
            "channel": {"id": "1", "login": "a", "displayName": "A", "game": "G",
            "title": "t", "viewers": 3}}))
        .unwrap();
        assert!(matches!(c, UiCommand::PickChannel { channel } if channel.login == "a"));
    }

    #[test]
    fn errors_keep_the_ipc_shape() {
        assert_eq!(
            ipc_error(&TwitchError::unauthorized()),
            json!({"error": "auth", "message": "Unauthorized", "status": 401})
        );
        assert_eq!(
            ipc_error(&TwitchError::Other("x".into())),
            json!({"error": "unknown", "message": "x"})
        );
    }
}
