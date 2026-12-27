// One Rust process runs the engine; the React window is only a view and is
// destroyed (not hidden) when it goes to the tray, so the tray costs no webview.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// JSON files + the one-time import of version 4 (Electron) data.
mod storage;

/// Heap accounting for the headless probes (tests only).
#[cfg(test)]
pub mod memstat {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering};
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);
    pub static PEAK: AtomicUsize = AtomicUsize::new(0);
    pub struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let p = System.alloc(l);
            if !p.is_null() {
                let now = LIVE.fetch_add(l.size(), Ordering::Relaxed) + l.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            System.dealloc(p, l);
            LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        }
    }
    #[global_allocator]
    static A: Counting = Counting;
    pub fn mb() -> (f64, f64) {
        let f = |v: usize| (v as f64 / 1048576.0 * 10.0).round() / 10.0;
        (
            f(LIVE.load(Ordering::Relaxed)),
            f(PEAK.load(Ordering::Relaxed)),
        )
    }
}
// Twitch layer: GQL client, service, PubSub, tracker.
mod twitch;
// The watch engine: pure rules plus the one task that owns the state.
mod engine;
// App shell: commands, engine task, login, updates, alerts.
mod app;

use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
};

fn open_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }
    // The UI draws its own title bar and window buttons (like the Electron app).
    // Hidden until the UI has rendered (`app_ui_ready`): a fresh webview is
    // blank, which flashed white on every opening from the tray.
    let background = app
        .try_state::<app::AppState>()
        .map_or(app::DARK_BACKGROUND, |s| {
            app::window_background(&s.settings)
        });
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("DropPilot")
        .inner_size(1200.0, 800.0)
        .min_inner_size(900.0, 600.0)
        .decorations(false)
        .background_color(background)
        .visible(false)
        .build();
    let win = match built {
        Ok(win) => win,
        Err(err) => {
            app::logs::note("window", format!("could not open: {err}"));
            return;
        }
    };
    // Never leave the user without a window if the UI fails to report.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        if !win.is_visible().unwrap_or(true) {
            let _ = win.show();
        }
    });
    app::power::set_efficient(false);
    if let Some(state) = app.try_state::<app::AppState>() {
        state.engine.set_snapshots(true);
    }
}

/// The release build aborts on a panic and has no console, so without this a
/// crash would leave no trace. Appends the panic to `logs/engine.log`.
fn log_panics(data_dir: &std::path::Path) {
    let dir = app::logs::log_dir(data_dir);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let _ = app::logs::append(&dir, &format!("{at} PANIC {info}\n"), app::logs::MAX_BYTES);
        default_hook(info);
    }));
}

/// The tray icon. Its labels follow the language set at startup.
fn build_tray(app: &tauri::App, german: bool) -> tauri::Result<()> {
    let (open_label, quit_label) = if german {
        ("Öffnen", "Beenden")
    } else {
        ("Open", "Quit")
    };
    let open = MenuItem::with_id(app, "open", open_label, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit_label, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("DropPilot")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => open_main(app),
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
    Ok(())
}

fn main() {
    let app = tauri::Builder::default()
        // First plugin, as its docs ask: a second start shows the running app
        // instead of a second engine watching next to it.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !app::autostart::is_hidden_start(&args) {
                open_main(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Before the engine starts: its first notices already use it.
            app.manage(app::alerts::AlertState::default());
            let dir = app::data_dir(app.path().app_data_dir()?);
            app::logs::init(&dir);
            log_panics(&dir);
            // Release builds take over the Electron data once (the marker file keeps
            // it to one run). Dev builds only on request, so a dev run never sets it.
            let import = !cfg!(debug_assertions)
                || std::env::var("DROPPILOT_IMPORT_LEGACY").as_deref() == Ok("1");
            if import {
                // `%APPDATA%` (Roaming) on Windows.
                if let Ok(roaming) = app.path().config_dir() {
                    // Overridable to try the bridge update on a copy.
                    let legacy = std::env::var_os("DROPPILOT_LEGACY_DIR")
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(|| storage::migrate::legacy_dir(&roaming));
                    // Nothing to import (`Ok(None)`) is the normal start: no line.
                    match storage::migrate::import_legacy(&legacy, &dir) {
                        Ok(None) => {}
                        Ok(Some(report)) => app::logs::note("import", format!("{report:?}")),
                        Err(err) => app::logs::note("import", format!("failed: {err}")),
                    }
                }
            }
            let handle = app.handle().clone();
            let state = tauri::async_runtime::block_on(async move { app::start(handle, &dir) });
            // Snapshots only once a window exists (`open_main` turns them on).
            state.engine.set_snapshots(false);
            app::power::set_efficient(true);
            let settings = state.settings.load().unwrap_or_default();
            app.manage(state);
            build_tray(app, app::alerts::is_german(&settings))?;
            app::updates::start(app.handle());
            // Re-point "start with Windows" at this exe (it also takes over the
            // Electron app's entry after the bridge update).
            if let Err(err) = app::autostart::apply(app::autostart::wants_autostart(
                &app.state::<app::AppState>()
                    .settings
                    .load()
                    .unwrap_or_default(),
            )) {
                app::logs::note("autostart", err);
            }
            // "Install and restart" comes back with the old run's arguments, so
            // with `--hidden` after an autostart. The user asked for that restart
            // from the window: show it again.
            let after_update = app::updates::take_restart_marker(
                &app.state::<app::AppState>().dir,
                &app.package_info().version.to_string(),
            );
            let hidden = app::autostart::is_hidden_start(&std::env::args().collect::<Vec<_>>());
            if after_update || !hidden {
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
            app::commands::stats_reset,
            app::commands::activity_list,
            app::commands::auth_session,
            app::commands::auth_login,
            app::commands::auth_cancel_login,
            app::commands::auth_show_login_window,
            app::commands::auth_revalidate,
            app::commands::auth_logout,
            app::commands::twitch_profile,
            app::commands::twitch_tracker_status,
            app::commands::twitch_user_pub_sub_status,
            app::commands::twitch_debug_emit_user_pub_sub_event,
            app::commands::app_get_version,
            app::commands::app_is_maximized,
            app::commands::app_window_control,
            app::commands::app_ui_ready,
            app::updates::app_check_updates,
            app::updates::app_download_update,
            app::updates::app_install_update,
            app::updates::app_update_status,
            app::updates::app_fetch_releases,
            app::commands::app_notify,
            app::commands::open_external,
            app::commands::webhook_send,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build app");

    app.run(|app, event| {
        // No window, no UI snapshots: the tray keeps only the engine's own state.
        if let RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } = &event
        {
            if label == "main" {
                app::power::set_efficient(true);
                if let Some(state) = app.try_state::<app::AppState>() {
                    state.engine.set_snapshots(false);
                    *state.snapshot.lock().unwrap_or_else(|e| e.into_inner()) =
                        serde_json::Value::Null;
                }
            }
        }
        if let RunEvent::Exit = event {
            app::updates::install_on_quit(app);
        }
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
