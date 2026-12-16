//! Twitch login in a Tauri window (port of `src/main/auth/index.ts`): device
//! code flow in a login window, then the twitch.tv cookies of that window go
//! into the session (proven in the phase-0 spike). The window shows Twitch's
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

pub async fn login(app: &AppHandle) -> Result<Value, String> {
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.close();
    }
    let state = app.state::<AppState>();
    let device = DeviceLogin::new(reqwest::Client::new(), &ProfileEnv::from_env());
    let (code, activate) = device.request_code().await.map_err(|e| e.to_string())?;
    let activate = Url::parse(&activate).map_err(|e| e.to_string())?;
    let sign_in = Url::parse(WEB_LOGIN_URL).map_err(|e| e.to_string())?;
    let window = WebviewWindowBuilder::new(app, LOGIN_LABEL, WebviewUrl::External(sign_in))
        .title(format!("Twitch Login · Code: {}", code.user_code))
        .inner_size(520.0, 760.0)
        .data_directory(login_webview_dir(&state))
        .build()
        .map_err(|e| e.to_string())?;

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
            return Err(e.to_string());
        }
    };

    let pairs = web_cookies(&window).await?;
    let _ = window.close();

    device
        .save_session(&state.sessions, &grant, &pairs)
        .await
        .map_err(|e| e.to_string())?;
    // The new token may belong to another account than the cached identity.
    state.service.reset_user_state();
    state.pubsub.notify_session_changed();
    state.engine.send(Command::SetAuth(AuthStatus::Ok));
    Ok(json!({
        "accessToken": grant.access_token,
        "refreshToken": grant.refresh_token,
        "expiresIn": grant.expires_in,
        "scopes": grant.scopes,
    }))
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
}
