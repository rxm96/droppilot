// Phase-0 spike: proves the two risky parts of the Tauri rewrite before any
// real porting starts (see docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md):
//   1. Tray mode with the webview *destroyed* (not hidden) → RAM floor.
//   2. Twitch device-code login in a Tauri webview, then reading the twitch.tv
//      cookies (incl. HttpOnly) the way the Electron AuthController does.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Phase 1: ported, tested storage + Electron import. Not wired into startup yet
// on purpose: running the import now on a dev machine would set the
// "already migrated" marker and copy a session that is stale by the time the
// real bridge release ships (phase 5).
#[allow(dead_code)]
mod storage;
// Phase 2: Twitch layer (GQL client, service, PubSub, tracker). Same reason.
#[allow(dead_code)]
mod twitch;
// Phase 3: engine (pure logic first). Same reason.
#[allow(dead_code)]
mod engine;
// Phase 4: app shell (storage, commands, engine task) for the React UI.
#[allow(dead_code)]
mod app;

use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder,
};

// The Android client id the Electron app uses ("kd1unb4b...") is rejected by
// the device endpoint as of 2026-12-16 ("invalid client"); the TV client id
// still works. The spike only checks the login window + cookie capture.
const TWITCH_CLIENT_ID: &str = "ue6666qo983tsx6so1t0vnawi233wa";
const TV_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 7.1; Smart Box C1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";
const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";

fn open_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("DropPilot (Tauri-Spike)")
        .inner_size(1100.0, 760.0)
        .build();
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct TokenError {
    #[serde(default)]
    message: Option<String>,
}

async fn login_spike(app: AppHandle) -> Result<String, String> {
    let http = reqwest::Client::new();
    let device: DeviceCode = http
        .post(DEVICE_URL)
        .header("Client-Id", TWITCH_CLIENT_ID)
        .form(&[("client_id", TWITCH_CLIENT_ID), ("scopes", "")])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    // The TV client's verification_uri carries no code, so Twitch would ask the
    // user for one. Prefill it, and show it in the title as a fallback.
    let mut url = Url::parse(&device.verification_uri).map_err(|e| e.to_string())?;
    if !url.query_pairs().any(|(k, _)| k == "device-code") {
        url.query_pairs_mut()
            .append_pair("device-code", &device.user_code);
    }
    let login = WebviewWindowBuilder::new(&app, "login", WebviewUrl::External(url))
        .title(format!("Twitch Login · Code: {}", device.user_code))
        .inner_size(520.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(device.expires_in);
    let interval = Duration::from_secs(device.interval.max(2));
    let mut token: Option<String> = None;
    while Instant::now() < deadline {
        tokio::time::sleep(interval).await;
        if app.get_webview_window("login").is_none() {
            return Err("Login-Fenster geschlossen".into());
        }
        let res = http
            .post(TOKEN_URL)
            .header("Client-Id", TWITCH_CLIENT_ID)
            .form(&[
                ("client_id", TWITCH_CLIENT_ID),
                ("device_code", device.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if res.status().is_success() {
            let body: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
            token = body["access_token"].as_str().map(str::to_owned);
            break;
        }
        let err: TokenError = res.json().await.unwrap_or(TokenError { message: None });
        match err.message.as_deref() {
            Some("authorization_pending") | Some("slow_down") | None => continue,
            Some(other) => return Err(format!("Token-Fehler: {other}")),
        }
    }
    let Some(token) = token else {
        return Err("Device-Code abgelaufen".into());
    };
    let gql = gql_probe(&http, &token).await;

    // WebView2 deadlocks if cookies are read on the event-loop thread, so read
    // them from a blocking worker (see tauri Webview::cookies docs).
    let reader = login.clone();
    let cookies = tauri::async_runtime::spawn_blocking(move || {
        reader.cookies_for_url(Url::parse("https://www.twitch.tv").unwrap())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let _ = login.close();

    // Names only: values include the web auth-token.
    let mut names: Vec<String> = cookies.iter().map(|c| c.name().to_string()).collect();
    names.sort();
    Ok(format!(
        "{} Cookies gelesen: {} | GQL Inventory: {gql}",
        names.len(),
        names.join(", ")
    ))
}

/// Can a token from the TV client id drive the drops GQL calls DropPilot needs?
/// Reports only the shape of the answer, never account data.
async fn gql_probe(http: &reqwest::Client, token: &str) -> String {
    let body = serde_json::json!({
        "operationName": "Inventory",
        "variables": { "fetchRewardCampaigns": true },
        "extensions": { "persistedQuery": { "version": 1,
            "sha256Hash": "8337eb8541b314040b0edde0c09c5c7a2783ba1960aa9edfbf3bac16d0fec404" } }
    });
    let res = http
        .post("https://gql.twitch.tv/gql")
        .header("Client-Id", TWITCH_CLIENT_ID)
        .header("Authorization", format!("OAuth {token}"))
        .header("User-Agent", TV_USER_AGENT)
        .json(&body)
        .send()
        .await;
    let res = match res {
        Ok(r) => r,
        Err(e) => return format!("Netzwerkfehler {e}"),
    };
    let status = res.status();
    let json: serde_json::Value = res.json().await.unwrap_or_default();
    let inv = &json["data"]["currentUser"]["inventory"];
    format!(
        "HTTP {status}, inventory={}, inProgress={}, errors={}",
        !inv.is_null(),
        inv["dropCampaignsInProgress"]
            .as_array()
            .map_or(0, |a| a.len()),
        json["errors"]
    )
}

/// `%APPDATA%` (Roaming) on Windows; the parent of the app's config dir elsewhere.
fn dirs_roaming(app: &tauri::App) -> Option<std::path::PathBuf> {
    app.path().config_dir().ok()
}

fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let open = MenuItem::with_id(app, "open", "Öffnen", true, None::<&str>)?;
            let login = MenuItem::with_id(app, "login", "Login testen", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Beenden", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &login, &quit])?;
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("DropPilot (Tauri-Spike)")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => open_main(app),
                    "login" => {
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let result = login_spike(handle.clone()).await;
                            let line = format!("[login-spike] {result:?}\n");
                            print!("{line}");
                            // Release builds have no console: leave the result on disk.
                            if let Ok(dir) = handle.path().app_data_dir() {
                                let _ = std::fs::create_dir_all(&dir);
                                let _ = std::fs::write(dir.join("login-spike.txt"), line);
                            }
                        });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        open_main(tray.app_handle());
                    }
                })
                .build(app)?;
            let dir = app::data_dir(app.path().app_data_dir()?);
            // Importing the Electron data is the bridge release's job (phase 5);
            // until then only on request, so dev runs never set the marker.
            if std::env::var("DROPPILOT_IMPORT_LEGACY").as_deref() == Ok("1") {
                if let Some(roaming) = dirs_roaming(app) {
                    let legacy = storage::migrate::legacy_dir(&roaming);
                    println!(
                        "[import] {:?}",
                        storage::migrate::import_legacy(&legacy, &dir)
                    );
                }
            }
            let handle = app.handle().clone();
            let state = tauri::async_runtime::block_on(async move { app::start(handle, &dir) });
            app.manage(state);
            if !std::env::args().any(|a| a == "--hidden") {
                open_main(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::commands::engine_command,
            app::commands::engine_snapshot,
            app::commands::settings_read,
            app::commands::settings_write,
            app::commands::stats_get,
            app::commands::stats_save,
            app::commands::stats_bump,
            app::commands::stats_reset,
            app::commands::auth_session,
            app::commands::auth_revalidate,
            app::commands::auth_logout,
            app::commands::twitch_profile,
            app::commands::twitch_tracker_status,
            app::commands::twitch_user_pub_sub_status,
            app::commands::app_get_version,
            app::commands::app_is_maximized,
            app::commands::app_window_control,
            app::commands::app_check_updates,
            app::commands::app_release_history,
            app::commands::app_notify,
            app::commands::open_external,
            app::commands::webhook_send,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build app");

    app.run(|_app, event| {
        // Closing the last window destroys its webview; keep the process alive in
        // the tray. Only an explicit exit (tray "Beenden") carries a code.
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}
