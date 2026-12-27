//! Twitch login in a Tauri window: device code flow in a login window, then the
//! twitch.tv cookies of that window go into the session. The window shows Twitch's
//! login form first and the prefilled activate page once the user is signed in:
//! opened directly, the activate page asks to confirm the code, then for the
//! login, then for the code again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::{now_ms, AppState};
use crate::engine::commands::Command;
use crate::engine::state::AuthStatus;
use crate::twitch::auth::{DeviceCode, DeviceLogin};
use crate::twitch::errors::{codes, TwitchError};
use crate::twitch::profile::ProfileEnv;

const LOGIN_LABEL: &str = "login";
const WEB_URL: &str = "https://www.twitch.tv";
const WEB_LOGIN_URL: &str = "https://www.twitch.tv/login";
/// Twitch's web session cookie: set once the user is signed in.
const WEB_AUTH_COOKIE: &str = "auth-token";
const SIGN_IN_CHECK: Duration = Duration::from_millis(700);
/// The code of a running login, or `null` once it is over.
pub const LOGIN_CODE_EVENT: &str = "auth/login-code";

/// What the main window shows while a login runs. The device code itself is
/// the secret and stays in Rust.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginCode {
    pub user_code: String,
    /// Unix ms; the code is no good after this.
    pub expires_at: i64,
}

fn login_code(code: &DeviceCode, now: i64) -> LoginCode {
    LoginCode {
        user_code: code.user_code.clone(),
        expires_at: now.saturating_add(code.expires_in.max(0).saturating_mul(1000)),
    }
}

/// Empties `slot` if it holds `user_code` (any code for `None`). A newer login
/// keeps its own code.
fn take_code(slot: &mut Option<LoginCode>, user_code: Option<&str>) -> bool {
    let current = slot
        .as_ref()
        .is_some_and(|c| user_code.is_none_or(|u| c.user_code == u));
    if current {
        *slot = None;
    }
    current
}

/// Puts the code of login `mine` into `slot`, unless a cancel or a newer login
/// bumped the generation to `now` while it waited for Twitch.
fn put_code(slot: &mut Option<LoginCode>, now: u64, mine: u64, code: LoginCode) -> bool {
    if now != mine {
        return false;
    }
    *slot = Some(code);
    true
}

/// `auth_session`'s answer: the stored session plus `pendingLogin` while a
/// login runs, so a window opened meanwhile shows the code too.
pub fn with_pending_login(session: Value, pending: Option<&LoginCode>) -> Value {
    let Some(code) = pending else {
        return session;
    };
    let mut reply = match session {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    reply.insert(
        "pendingLogin".into(),
        serde_json::to_value(code).unwrap_or(Value::Null),
    );
    Value::Object(reply)
}

fn slot(app: &AppHandle) -> std::sync::MutexGuard<'_, Option<LoginCode>> {
    app.state::<AppState>()
        .inner()
        .login_code
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn pending_code(app: &AppHandle) -> Option<LoginCode> {
    slot(app).clone()
}

fn generation(app: &AppHandle) -> &AtomicU64 {
    &app.state::<AppState>().inner().login_generation
}

/// Drops the pending code and tells the UI the login is over. The lock is held
/// across the emit, so this "over" cannot land after a newer login's code.
fn clear_code(app: &AppHandle, user_code: Option<&str>) {
    let mut slot = slot(app);
    if take_code(&mut slot, user_code) {
        let _ = app.emit(LOGIN_CODE_EVENT, Value::Null);
    }
}

/// The code is public for as long as this lives; every exit of the login drops it.
struct PendingCode {
    app: AppHandle,
    user_code: String,
}

impl PendingCode {
    /// None if login `mine` was cancelled or replaced meanwhile. Checked and
    /// emitted under the slot lock, which `cancel` takes too.
    fn publish(app: &AppHandle, mine: u64, code: LoginCode) -> Option<Self> {
        let user_code = code.user_code.clone();
        let mut slot = slot(app);
        let now = generation(app).load(Ordering::SeqCst);
        if !put_code(&mut slot, now, mine, code.clone()) {
            return None;
        }
        let _ = app.emit(LOGIN_CODE_EVENT, code);
        Some(Self {
            app: app.clone(),
            user_code,
        })
    }

    /// False once the user cancelled or a newer login took over.
    fn is_current(app: &AppHandle, user_code: &str) -> bool {
        slot(app).as_ref().is_some_and(|c| c.user_code == user_code)
    }
}

impl Drop for PendingCode {
    fn drop(&mut self) {
        clear_code(&self.app, Some(&self.user_code));
    }
}

/// Cancel from the main window: the UI goes idle at once; `login()` rejects
/// with "cancelled" at its next poll, or before its window opens.
pub fn cancel(app: &AppHandle) {
    {
        let mut slot = slot(app);
        generation(app).fetch_add(1, Ordering::SeqCst);
        if take_code(&mut slot, None) {
            let _ = app.emit(LOGIN_CODE_EVENT, Value::Null);
        }
    }
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.close();
    }
}

/// Brings the login window to the front (it may be behind the main window).
pub fn show_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// The login window keeps its own browser data, so "forget web login" can drop
/// it without touching the main window's storage (theme, activity feed).
pub fn login_webview_dir(state: &AppState) -> PathBuf {
    state.dir.join("login-webview")
}

/// The window's twitch.tv cookies as name/value pairs, HttpOnly ones included.
async fn web_cookies(window: &WebviewWindow) -> Result<Vec<(String, String)>, String> {
    // WebView2 deadlocks when cookies are read on the event-loop thread.
    let reader = window.clone();
    let cookies = tauri::async_runtime::spawn_blocking(move || {
        reader.cookies_for_url(Url::parse(WEB_URL).expect("static url"))
    })
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or_default();
    Ok(cookies
        .iter()
        .map(|c| (c.name().to_string(), c.value().to_string()))
        .collect())
}

fn signed_in(cookies: &[(String, String)]) -> bool {
    cookies
        .iter()
        .any(|(name, value)| name == WEB_AUTH_COOKIE && !value.is_empty())
}

/// Moves the window on to the activate page once the user is signed in.
async fn activate_after_sign_in(app: AppHandle, window: WebviewWindow, activate: Url) {
    while app.get_webview_window(LOGIN_LABEL).is_some() {
        if web_cookies(&window).await.is_ok_and(|c| signed_in(&c)) {
            let _ = window.navigate(activate);
            return;
        }
        tokio::time::sleep(SIGN_IN_CHECK).await;
    }
}

/// The code the UI translates for a failed login (`error.auth.*`). The detail
/// goes to `logs/engine.log` only: it is English and technical.
fn login_error_code(err: &TwitchError) -> &'static str {
    match err.code() {
        Some(code @ (codes::AUTH_LOGIN_CANCELLED | codes::AUTH_LOGIN_TIMED_OUT)) => code,
        _ => codes::AUTH_LOGIN_FAILED,
    }
}

/// Rejects with an `auth.login_*` code, never with free text.
pub async fn login(app: &AppHandle) -> Result<Value, String> {
    run_login(app).await.map_err(|err| {
        let code = login_error_code(&err);
        // A closed window is not an error. The release build has no console.
        if code != codes::AUTH_LOGIN_CANCELLED {
            let dir = super::logs::log_dir(&app.state::<AppState>().dir);
            let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
            let line = format!("{at} [auth] login failed: {err}\n");
            let _ = super::logs::append(&dir, &line, super::logs::MAX_BYTES);
        }
        code.to_string()
    })
}

fn other(err: impl ToString) -> TwitchError {
    TwitchError::Other(err.to_string())
}

async fn run_login(app: &AppHandle) -> Result<Value, TwitchError> {
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.close();
    }
    let state = app.state::<AppState>();
    let mine = state.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let cancelled =
        || TwitchError::service(codes::AUTH_LOGIN_CANCELLED, "cancelled before the code");
    let device = DeviceLogin::new(reqwest::Client::new(), &ProfileEnv::from_env());
    let (code, activate) = device.request_code().await?;
    if state.login_generation.load(Ordering::SeqCst) != mine {
        return Err(cancelled());
    }
    let activate = Url::parse(&activate).map_err(other)?;
    let sign_in = Url::parse(WEB_LOGIN_URL).map_err(other)?;
    let window = WebviewWindowBuilder::new(app, LOGIN_LABEL, WebviewUrl::External(sign_in))
        .title(format!("Twitch Login · Code: {}", code.user_code))
        .inner_size(520.0, 760.0)
        .data_directory(login_webview_dir(&state))
        .build()
        .map_err(other)?;
    let Some(pending) = PendingCode::publish(app, mine, login_code(&code, now_ms())) else {
        let _ = window.close();
        return Err(cancelled());
    };

    let mover = tauri::async_runtime::spawn(activate_after_sign_in(
        app.clone(),
        window.clone(),
        activate,
    ));
    let watcher = app.clone();
    let user_code = pending.user_code.clone();
    let grant = device
        .poll_token(&code, move || {
            watcher.get_webview_window(LOGIN_LABEL).is_none()
                || !PendingCode::is_current(&watcher, &user_code)
        })
        .await;
    mover.abort();
    let grant = match grant {
        Ok(g) => g,
        Err(e) => {
            // After a cancel or a newer login, the window with this label is
            // gone or belongs to the newer login.
            if PendingCode::is_current(app, &pending.user_code) {
                let _ = window.close();
            }
            return Err(e);
        }
    };

    let pairs = web_cookies(&window).await;
    let _ = window.close();
    let pairs = pairs.map_err(TwitchError::Other)?;

    device.save_session(&state.sessions, &grant, &pairs).await?;
    // The new token may belong to another account than the cached identity.
    state.service.reset_user_state();
    state.pubsub.notify_session_changed();
    state.engine.send(Command::SetAuth(AuthStatus::Ok));
    // Tokens stay in Rust: the UI only needs to know the login worked.
    Ok(json!({ "ok": true }))
}

/// Signs the login window out of twitch.tv (explicit logout / account switch).
/// Deletes a whole browser profile, so it must not run on the event loop.
pub fn forget_web_login(app: &AppHandle) {
    // The window has to be gone before its folder. Only the event loop
    // destroys it at once; from here `destroy` would merely be queued.
    let (done, destroyed) = std::sync::mpsc::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        if let Some(win) = handle.get_webview_window(LOGIN_LABEL) {
            let _ = win.destroy();
        }
        let _ = done.send(());
    });
    if queued.is_ok() {
        // An error means the event loop is gone, and the window with it.
        let _ = destroyed.recv();
    }
    let state = app.state::<AppState>();
    let _ = std::fs::remove_dir_all(login_webview_dir(&state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_filled_auth_cookie_counts_as_signed_in() {
        let of = |pairs: &[(&str, &str)]| {
            let pairs: Vec<_> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            signed_in(&pairs)
        };
        assert!(of(&[("unique_id", "x"), ("auth-token", "abc")]));
        assert!(!of(&[("auth-token", "")]));
        assert!(!of(&[("api_token", "abc")]));
        assert!(!of(&[]));
    }

    fn device_code(expires_in: i64) -> DeviceCode {
        DeviceCode {
            device_code: "secret".into(),
            user_code: "WDJBMJHT".into(),
            verification_uri: None,
            expires_in,
            interval: 5,
        }
    }

    #[test]
    fn the_ui_gets_the_user_code_but_never_the_device_code() {
        let code = login_code(&device_code(1800), 1_000);
        assert_eq!(
            code,
            LoginCode {
                user_code: "WDJBMJHT".into(),
                expires_at: 1_801_000,
            }
        );
        let json = serde_json::to_value(&code).expect("serializes");
        assert_eq!(json["userCode"], "WDJBMJHT");
        assert_eq!(json["expiresAt"], 1_801_000);
        assert!(!json.to_string().contains("secret"));
    }

    #[test]
    fn an_odd_expiry_from_twitch_stays_safe() {
        assert_eq!(login_code(&device_code(-5), 1_000).expires_at, 1_000);
        let code = login_code(&device_code(i64::MAX), i64::MAX - 1);
        assert_eq!(code.expires_at, i64::MAX);
    }

    #[test]
    fn a_login_cancelled_or_replaced_while_waiting_for_twitch_shows_no_code() {
        let code = login_code(&device_code(60), 0);
        let mut slot = None;
        // Cancel (or a newer login) bumped the generation from 3 to 4.
        assert!(!put_code(&mut slot, 4, 3, code.clone()));
        assert_eq!(slot, None);
        assert!(put_code(&mut slot, 4, 4, code.clone()));
        assert_eq!(slot, Some(code));
    }

    #[test]
    fn an_old_login_does_not_clear_the_code_of_a_newer_one() {
        let code = login_code(&device_code(60), 0);
        let mut slot = Some(code.clone());
        assert!(!take_code(&mut slot, Some("OLDCODE1")));
        assert_eq!(slot, Some(code.clone()));
        assert!(take_code(&mut slot, Some("WDJBMJHT")));
        assert_eq!(slot, None);
        assert!(!take_code(&mut slot, Some("WDJBMJHT")));
        // Cancel clears whatever runs.
        let mut slot = Some(code);
        assert!(take_code(&mut slot, None));
        assert!(!take_code(&mut slot, None));
    }

    #[test]
    fn the_session_answer_carries_a_running_login() {
        let code = login_code(&device_code(60), 0);
        assert_eq!(with_pending_login(Value::Null, None), Value::Null);
        let session = json!({ "accessToken": "tok" });
        assert_eq!(with_pending_login(session.clone(), None), session);
        let reply = with_pending_login(Value::Null, Some(&code));
        assert_eq!(reply["pendingLogin"]["userCode"], "WDJBMJHT");
        assert!(reply.get("accessToken").is_none());
        let reply = with_pending_login(session, Some(&code));
        assert_eq!(reply["accessToken"], "tok");
        assert_eq!(reply["pendingLogin"]["expiresAt"], 60_000);
    }

    #[test]
    fn login_errors_reach_the_ui_as_auth_codes() {
        let service = |code| TwitchError::service(code, "detail");
        assert_eq!(
            login_error_code(&service(codes::AUTH_LOGIN_CANCELLED)),
            "auth.login_cancelled"
        );
        assert_eq!(
            login_error_code(&service(codes::AUTH_LOGIN_TIMED_OUT)),
            "auth.login_timed_out"
        );
        // Anything without a login code is a plain "login failed".
        assert_eq!(
            login_error_code(&service(codes::GQL_FAILED)),
            "auth.login_failed"
        );
        assert_eq!(
            login_error_code(&TwitchError::Other(
                "Device code request failed: 503".into()
            )),
            "auth.login_failed"
        );
        assert_eq!(
            login_error_code(&TwitchError::unauthorized()),
            "auth.login_failed"
        );
    }
}
