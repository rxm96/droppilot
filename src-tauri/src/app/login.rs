//! Twitch login in a Tauri window: device code flow in a login window, then the
//! twitch.tv cookies of that window go into the session. The window shows Twitch's
//! login form first and the prefilled activate page once the user is signed in:
//! opened directly, the activate page asks to confirm the code, then for the
//! login, then for the code again.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::AppState;
use crate::engine::commands::Command;
use crate::engine::state::AuthStatus;
use crate::twitch::auth::DeviceLogin;
use crate::twitch::errors::{codes, TwitchError};
use crate::twitch::profile::ProfileEnv;

const LOGIN_LABEL: &str = "login";
const WEB_URL: &str = "https://www.twitch.tv";
const WEB_LOGIN_URL: &str = "https://www.twitch.tv/login";
/// Twitch's web session cookie: set once the user is signed in.
const WEB_AUTH_COOKIE: &str = "auth-token";
const SIGN_IN_CHECK: Duration = Duration::from_millis(700);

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
    let device = DeviceLogin::new(reqwest::Client::new(), &ProfileEnv::from_env());
    let (code, activate) = device.request_code().await?;
    let activate = Url::parse(&activate).map_err(other)?;
    let sign_in = Url::parse(WEB_LOGIN_URL).map_err(other)?;
    let window = WebviewWindowBuilder::new(app, LOGIN_LABEL, WebviewUrl::External(sign_in))
        .title(format!("Twitch Login · Code: {}", code.user_code))
        .inner_size(520.0, 760.0)
        .data_directory(login_webview_dir(&state))
        .build()
        .map_err(other)?;

    let mover = tauri::async_runtime::spawn(activate_after_sign_in(
        app.clone(),
        window.clone(),
        activate,
    ));
    let watcher = app.clone();
    let grant = device
        .poll_token(&code, move || {
            watcher.get_webview_window(LOGIN_LABEL).is_none()
        })
        .await;
    mover.abort();
    let grant = match grant {
        Ok(g) => g,
        Err(e) => {
            let _ = window.close();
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
pub fn forget_web_login(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.destroy();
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
