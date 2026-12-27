//! In-app updates: the Electron app's `autoUpdater` flow (check, download with
//! progress, install and restart) on `tauri-plugin-updater`.
//!
//! The channel decides which GitHub release counts: "stable" skips
//! prereleases, "preview" takes the newest of both. The updater then reads that
//! release's `latest.json` and verifies the installer against the public key in
//! `tauri.conf.json`. Releases without a `latest.json` (the Electron ones) are
//! no update for this app.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use super::AppState;

const RELEASES_URL: &str = "https://api.github.com/repos/rxm96/droppilot/releases?per_page=100";
const FEED_ASSET: &str = "latest.json";
const STATUS_EVENT: &str = "app/updateStatus";
/// Same rhythm as the Electron app.
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the update download may go without receiving a byte. The download
/// as a whole has no limit, so a slow connection still finishes; a stalled one
/// (after sleep or a network change) fails and frees the next check.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// File in the data folder, written by "install and restart" with the version
/// that starts the installer. The installer opens the new version with this
/// run's arguments; after an autostart those hold `--hidden`, and without the
/// file the app would come back in the tray only.
const RESTART_MARKER: &str = "show-after-update";

#[derive(Default)]
pub struct UpdateState(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    found: Option<Found>,
    /// The verified installer, once downloaded.
    installer: Option<Vec<u8>>,
    downloading: bool,
    /// Version the user was told about, to announce each one once.
    announced: Option<String>,
    /// Last status sent, so a window opened later can show it.
    status: Option<Value>,
}

#[derive(Clone)]
struct Found {
    update: Update,
    notes: Option<String>,
}

impl UpdateState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

impl Release {
    fn feed(&self) -> Option<&str> {
        let asset = self.assets.iter().find(|a| a.name == FEED_ASSET)?;
        Some(&asset.browser_download_url)
    }
}

/// The highest version this channel may install, with its feed.
fn pick_release(releases: &[Release], allow_prerelease: bool) -> Option<(&Release, &str)> {
    releases
        .iter()
        .filter(|r| !r.draft && (allow_prerelease || !r.prerelease))
        .filter_map(|r| {
            let version = semver::Version::parse(r.tag_name.trim_start_matches(['v', 'V'])).ok()?;
            Some((version, r, r.feed()?))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r, feed)| (r, feed))
}

fn allows_prerelease(settings: &Value) -> bool {
    settings["updateChannel"].as_str() == Some("preview")
}

/// Updates exist for the Windows release build only, like in the Electron app.
const SUPPORTED: bool = cfg!(all(windows, not(debug_assertions)));

fn unsupported() -> Value {
    json!({"ok": false, "status": "unsupported"})
}

fn failed(message: impl ToString) -> Value {
    json!({"ok": false, "status": "error", "message": message.to_string()})
}

/// Overridable so an update can be tried against a local server. The installer
/// must still carry our signature.
fn releases_url() -> String {
    std::env::var("DROPPILOT_RELEASES_URL").unwrap_or_else(|_| RELEASES_URL.into())
}

async fn fetch_releases() -> Result<(u16, Value), String> {
    let res = reqwest::Client::new()
        .get(releases_url())
        // GitHub refuses requests without a user agent.
        .header("User-Agent", "DropPilot")
        .header("Accept", "application/vnd.github+json")
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    Ok((status, res.json().await.unwrap_or(Value::Null)))
}

async fn find_update(app: &AppHandle) -> Result<Option<Found>, String> {
    let preview = allows_prerelease(
        &app.state::<AppState>()
            .settings
            .load()
            .unwrap_or(Value::Null),
    );
    let (status, body) = fetch_releases().await?;
    if !(200..300).contains(&status) {
        return Err(format!("GitHub API {status}"));
    }
    let releases: Vec<Release> = serde_json::from_value(body).map_err(|e| e.to_string())?;
    let Some((release, feed)) = pick_release(&releases, preview) else {
        return Ok(None);
    };
    let feed = url::Url::parse(feed).map_err(|e| e.to_string())?;
    let update = app
        .updater_builder()
        .endpoints(vec![feed])
        .map_err(|e| e.to_string())?
        // Without these the updater waits forever on a connection that never
        // answers. `timeout` caps the check; the client settings also apply to
        // the download of the returned update.
        .timeout(REQUEST_TIMEOUT)
        .configure_client(|client| {
            client
                .connect_timeout(REQUEST_TIMEOUT)
                .read_timeout(STALL_TIMEOUT)
        })
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    Ok(update.map(|update| Found {
        update,
        notes: release.body.clone(),
    }))
}

fn publish(app: &AppHandle, status: Value) {
    let announce = {
        let state = app.state::<UpdateState>();
        let mut inner = state.lock();
        inner.status = Some(status.clone());
        announcement(&mut inner.announced, &status)
    };
    if let Some((version, downloaded)) = announce {
        super::alerts::announce_update(app, &version, downloaded);
    }
    let _ = app.emit(STATUS_EVENT, status);
}

/// Notify once per found version, and when it is ready to install.
fn announcement(announced: &mut Option<String>, status: &Value) -> Option<(String, bool)> {
    let version = status["version"].as_str()?.to_string();
    match status["status"].as_str()? {
        "available" if announced.as_ref() != Some(&version) => {
            *announced = Some(version.clone());
            Some((version, false))
        }
        "downloaded" => Some((version, true)),
        _ => None,
    }
}

/// `{status, version, releaseNotes}`; the bridge turns the raw release body
/// into the user-facing notes.
fn describe(status: &str, found: &Found) -> Value {
    json!({"status": status, "version": found.update.version, "releaseNotes": found.notes})
}

/// A running or finished download, which a new check must not reset.
fn download_status(state: &UpdateState) -> Option<Value> {
    let inner = state.lock();
    (inner.downloading || inner.installer.is_some())
        .then(|| inner.status.clone())
        .flatten()
}

async fn check(app: &AppHandle) -> Result<Value, String> {
    let found = find_update(app).await?;
    // A download may have started while the request was running.
    if let Some(status) = download_status(&app.state::<UpdateState>()) {
        return Ok(status);
    }
    let status = match &found {
        Some(found) => describe("available", found),
        None => json!({"status": "none"}),
    };
    app.state::<UpdateState>().lock().found = found;
    Ok(status)
}

/// Checks at start and then hourly, window or not.
pub fn start(app: &AppHandle) {
    app.manage(UpdateState::default());
    if !SUPPORTED {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            if download_status(&app.state::<UpdateState>()).is_none() {
                match check(&app).await {
                    Ok(status) => publish(&app, status),
                    // The next round tries again; a manual check shows the error.
                    Err(err) => super::logs::note("update", format!("check failed: {err}")),
                }
            }
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

#[tauri::command]
pub async fn app_check_updates(app: AppHandle) -> Value {
    if !SUPPORTED {
        return unsupported();
    }
    let known = download_status(&app.state::<UpdateState>());
    let result = match known {
        Some(status) => Ok(status),
        None => check(&app).await,
    };
    match result {
        Ok(mut status) => {
            app.state::<UpdateState>().lock().status = Some(status.clone());
            status["ok"] = json!(true);
            status
        }
        Err(err) => failed(err),
    }
}

/// The last known status, for a window that opened after it was sent.
#[tauri::command]
pub fn app_update_status(state: State<'_, UpdateState>) -> Option<Value> {
    state.lock().status.clone()
}

fn begin_download(state: &UpdateState) -> Result<Option<Found>, String> {
    let mut inner = state.lock();
    if inner.downloading || inner.installer.is_some() {
        return Ok(None);
    }
    let found = inner.found.clone().ok_or("Check for updates first")?;
    inner.downloading = true;
    Ok(Some(found))
}

#[tauri::command]
pub async fn app_download_update(app: AppHandle) -> Value {
    if !SUPPORTED {
        return unsupported();
    }
    let found = match begin_download(&app.state::<UpdateState>()) {
        Ok(Some(found)) => found,
        Ok(None) => return json!({"ok": true}),
        Err(err) => return failed(err),
    };
    let started = std::time::Instant::now();
    let (mut received, mut last_percent) = (0u64, None);
    let progress = |chunk: usize, total: Option<u64>| {
        received += chunk as u64;
        let total = total.unwrap_or(0);
        let percent = (received * 100).checked_div(total).unwrap_or(0).min(100);
        // One event per percent, not per network chunk.
        if last_percent == Some(percent) {
            return;
        }
        last_percent = Some(percent);
        let mut status = describe("downloading", &found);
        status["percent"] = json!(percent);
        status["transferred"] = json!(received);
        status["total"] = json!(total);
        status["bytesPerSecond"] =
            json!((received as f64 / started.elapsed().as_secs_f64().max(0.001)).round());
        publish(&app, status);
    };
    // Checks the signature before it returns.
    let result = found.update.download(progress, || {}).await;
    let state = app.state::<UpdateState>();
    match result {
        Ok(installer) => {
            {
                let mut inner = state.lock();
                inner.downloading = false;
                inner.installer = Some(installer);
            }
            publish(&app, describe("downloaded", &found));
            json!({"ok": true})
        }
        Err(err) => {
            state.lock().downloading = false;
            publish(&app, describe("available", &found));
            failed(err)
        }
    }
}

/// Starts the installer, which closes this app and opens the new version.
#[tauri::command]
pub async fn app_install_update(app: AppHandle) -> Value {
    if !SUPPORTED {
        return unsupported();
    }
    let ready = {
        let state = app.state::<UpdateState>();
        let inner = state.lock();
        inner.found.clone().zip(inner.installer.clone())
    };
    let Some((found, installer)) = ready else {
        return failed("No downloaded update");
    };
    let marker = app.state::<AppState>().dir.join(RESTART_MARKER);
    let version = app.package_info().version.to_string();
    if let Err(err) = std::fs::write(&marker, version) {
        super::logs::note("update", format!("restart marker not written: {err}"));
    }
    // On success this ends the process and does not return.
    match found.update.install(installer) {
        Ok(()) => json!({"ok": true}),
        Err(err) => {
            let _ = std::fs::remove_file(&marker);
            failed(err)
        }
    }
}

/// Whether this start is the restart after "install and restart", which shows
/// the window even with `--hidden`. Removes the marker, so it counts once.
pub fn take_restart_marker(dir: &Path, running: &str) -> bool {
    let marker = dir.join(RESTART_MARKER);
    let from = std::fs::read_to_string(&marker).ok();
    if from.is_some() {
        let _ = std::fs::remove_file(&marker);
    }
    is_restart_after_update(from.as_deref(), running)
}

/// A marker with the running version is left from an install that never
/// finished; only another version means the update brought this start.
fn is_restart_after_update(from: Option<&str>, running: &str) -> bool {
    from.is_some_and(|from| from.trim() != running)
}

/// "Later" in the update dialog: a downloaded update installs when the user quits,
/// without opening the app again.
pub fn install_on_quit(app: &AppHandle) {
    let Some(state) = app.try_state::<UpdateState>() else {
        return;
    };
    let ready = {
        let mut inner = state.lock();
        let installer = inner.installer.take();
        inner.found.take().zip(installer)
    };
    if let Some((found, installer)) = ready {
        if let Err(err) = found.update.restart_after_install(false).install(installer) {
            super::logs::note("update", format!("install on quit failed: {err}"));
        }
    }
}

/// GitHub's release list for the update history (`loadReleaseHistory` in the UI).
#[tauri::command]
pub async fn app_fetch_releases() -> Result<Value, String> {
    let (status, body) = fetch_releases().await?;
    Ok(json!({"status": status, "body": body}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_restart_marker_counts_once_and_only_for_a_new_version() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join(RESTART_MARKER);
        assert!(!take_restart_marker(dir.path(), "5.0.2"));

        std::fs::write(&marker, "5.0.1").unwrap();
        assert!(take_restart_marker(dir.path(), "5.0.2"));
        assert!(!marker.exists());
        assert!(!take_restart_marker(dir.path(), "5.0.2"));

        // The installer never ran: the same version starts again.
        std::fs::write(&marker, "5.0.1\n").unwrap();
        assert!(!take_restart_marker(dir.path(), "5.0.1"));
        assert!(!marker.exists());
    }

    fn release(tag: &str, prerelease: bool, draft: bool, feed: bool) -> Value {
        let mut assets = vec![json!({"name": "latest.yml", "browser_download_url": "https://x/y"})];
        if feed {
            assets.push(json!({
                "name": "latest.json",
                "browser_download_url": format!("https://x/{tag}/latest.json"),
            }));
        }
        json!({"tag_name": tag, "prerelease": prerelease, "draft": draft, "body": null, "assets": assets})
    }

    fn pick(releases: Value, preview: bool) -> Option<String> {
        let releases: Vec<Release> = serde_json::from_value(releases).unwrap();
        pick_release(&releases, preview).map(|(r, feed)| {
            assert_eq!(feed, format!("https://x/{}/latest.json", r.tag_name));
            r.tag_name.clone()
        })
    }

    #[test]
    fn stable_skips_prereleases_and_preview_takes_the_newest() {
        let list = json!([
            release("v5.1.0-rc.1", true, false, true),
            release("v5.0.0", false, false, true)
        ]);
        assert_eq!(pick(list.clone(), false).as_deref(), Some("v5.0.0"));
        assert_eq!(pick(list, true).as_deref(), Some("v5.1.0-rc.1"));
    }

    #[test]
    fn the_version_decides_not_the_list_order() {
        let list = json!([
            release("v5.0.9", false, false, true),
            release("v5.0.10", false, false, true),
            release("v5.0.10-rc.2", true, false, true)
        ]);
        assert_eq!(pick(list, true).as_deref(), Some("v5.0.10"));
    }

    #[test]
    fn electron_releases_drafts_and_odd_tags_are_no_update() {
        let list = json!([
            release("v9.0.0", false, true, true),
            release("nightly", false, false, true),
            release("v4.2.2", false, false, false)
        ]);
        assert_eq!(pick(list, true), None);
    }

    #[test]
    fn a_version_is_announced_once_and_again_when_ready() {
        let mut seen = None;
        let found = json!({"status": "available", "version": "5.0.0"});
        assert_eq!(
            announcement(&mut seen, &found),
            Some(("5.0.0".into(), false))
        );
        assert_eq!(announcement(&mut seen, &found), None);
        assert_eq!(announcement(&mut seen, &json!({"status": "none"})), None);
        let ready = json!({"status": "downloaded", "version": "5.0.0"});
        assert_eq!(
            announcement(&mut seen, &ready),
            Some(("5.0.0".into(), true))
        );
    }

    #[test]
    fn only_the_preview_channel_allows_prereleases() {
        assert!(allows_prerelease(&json!({"updateChannel": "preview"})));
        assert!(!allows_prerelease(&json!({"updateChannel": "stable"})));
        assert!(!allows_prerelease(&Value::Null));
    }
}
