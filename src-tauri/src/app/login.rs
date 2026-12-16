//! Twitch login in a Tauri window (port of `src/main/auth/index.ts`): device
//! code flow, the activate page prefilled in a login window, then the twitch.tv
//! cookies of that window go into the session (proven in the phase-0 spike).

use std::path::PathBuf;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

use super::AppState;
use crate::engine::commands::Command;
use crate::engine::state::AuthStatus;
use crate::twitch::auth::DeviceLogin;
use crate::twitch::profile::ProfileEnv;

const LOGIN_LABEL: &str = "login";

/// The login window keeps its own browser data, so "forget web login" can drop
/// it without touching the main window's storage (theme, activity feed).
pub fn login_webview_dir(state: &AppState) -> PathBuf {
    state.dir.join("login-webview")
}

pub async fn login(app: &AppHandle) -> Result<Value, String> {
    if let Some(win) = app.get_webview_window(LOGIN_LABEL) {
        let _ = win.close();
    }
    let state = app.state::<AppState>();
    let device = DeviceLogin::new(reqwest::Client::new(), &ProfileEnv::from_env());
    let (code, url) = device.request_code().await.map_err(|e| e.to_string())?;
    let url = Url::parse(&url).map_err(|e| e.to_string())?;
    let window = WebviewWindowBuilder::new(app, LOGIN_LABEL, WebviewUrl::External(url))
        .title(format!("Twitch Login · Code: {}", code.user_code))
        .inner_size(520.0, 760.0)
        .data_directory(login_webview_dir(&state))
        .build()
        .map_err(|e| e.to_string())?;

    let watcher = app.clone();
    let grant = device
        .poll_token(&code, move || {
            watcher.get_webview_window(LOGIN_LABEL).is_none()
        })
        .await;
    let grant = match grant {
        Ok(g) => g,
        Err(e) => {
            let _ = window.close();
            return Err(e.to_string());
        }
    };

    // WebView2 deadlocks when cookies are read on the event-loop thread.
    let reader = window.clone();
    let cookies = tauri::async_runtime::spawn_blocking(move || {
        reader.cookies_for_url(Url::parse("https://www.twitch.tv").expect("static url"))
    })
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or_default();
    let _ = window.close();
    let pairs: Vec<(String, String)> = cookies
        .iter()
        .map(|c| (c.name().to_string(), c.value().to_string()))
        .collect();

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
