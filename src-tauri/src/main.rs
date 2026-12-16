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

    let url = Url::parse(&device.verification_uri).map_err(|e| e.to_string())?;
    let login = WebviewWindowBuilder::new(&app, "login", WebviewUrl::External(url))
        .title("Twitch Login")
        .inner_size(520.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(device.expires_in);
    let interval = Duration::from_secs(device.interval.max(2));
    let mut got_token = false;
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
            got_token = true;
            break;
        }
        let err: TokenError = res.json().await.unwrap_or(TokenError { message: None });
        match err.message.as_deref() {
            Some("authorization_pending") | Some("slow_down") | None => continue,
            Some(other) => return Err(format!("Token-Fehler: {other}")),
        }
    }
    if !got_token {
        return Err("Device-Code abgelaufen".into());
    }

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
        "{} Cookies gelesen: {}",
        names.len(),
        names.join(", ")
    ))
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
            if !std::env::args().any(|a| a == "--hidden") {
                open_main(app.handle());
            }
            Ok(())
        })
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
