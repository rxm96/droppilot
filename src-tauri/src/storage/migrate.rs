//! One-time import of the Electron app's data (`%APPDATA%\droppilot`) into the
//! Tauri data dir, so users stay logged in and keep settings and stats after
//! the bridge update. The legacy files are copied, never moved or deleted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{
    atomic_write, read_raw_json, RawJsonRead, SESSION_FILE, SETTINGS_BACKUP_FILE, SETTINGS_FILE,
    STATS_BACKUP_FILE, STATS_FILE,
};

/// Written once the import ran. Without it, a user who logs out (which deletes
/// session.json) would get the old Electron session imported again.
pub const MARKER_FILE: &str = "migrated-from-electron.json";

/// Primary files with a backup mirror: a corrupt legacy primary is restored
/// from its backup, because the stores only fall back to a backup when the
/// primary is corrupt, not when it is missing.
const BACKUPS: [(&str, &str); 2] = [
    (SETTINGS_FILE, SETTINGS_BACKUP_FILE),
    (STATS_FILE, STATS_BACKUP_FILE),
];

const FILES: [&str; 5] = [
    SETTINGS_FILE,
    SETTINGS_BACKUP_FILE,
    SESSION_FILE,
    STATS_FILE,
    STATS_BACKUP_FILE,
];

#[derive(Debug, Default, PartialEq)]
pub struct MigrationReport {
    pub copied: Vec<&'static str>,
    /// Legacy files that were blank/unparseable and therefore not copied.
    pub skipped_corrupt: Vec<&'static str>,
    /// Corrupt legacy primaries that were restored from their backup instead.
    pub restored_from_backup: Vec<&'static str>,
}

/// Electron's `app.getPath("userData")`: `<roaming appdata>/<package name>`.
pub fn legacy_dir(roaming_app_data: &Path) -> PathBuf {
    roaming_app_data.join("droppilot")
}

/// Imports once. Returns `Ok(None)` when it already ran or there is nothing to
/// import. Files that already exist in `new_dir` are never overwritten.
pub fn import_legacy(legacy: &Path, new_dir: &Path) -> io::Result<Option<MigrationReport>> {
    let marker = new_dir.join(MARKER_FILE);
    if marker.exists() || !legacy.is_dir() {
        return Ok(None);
    }
    let mut report = MigrationReport::default();
    for name in FILES {
        let from = legacy.join(name);
        let to = new_dir.join(name);
        if to.exists() {
            continue;
        }
        match read_raw_json(&from) {
            RawJsonRead::Ok(value) => {
                atomic_write(&to, &serde_json::to_string_pretty(&value)?)?;
                report.copied.push(name);
            }
            RawJsonRead::Corrupt => {
                report.skipped_corrupt.push(name);
                let backup = BACKUPS
                    .iter()
                    .find(|(p, _)| *p == name)
                    .map(|(_, b)| legacy.join(b));
                if let Some(RawJsonRead::Ok(value)) = backup.as_deref().map(read_raw_json) {
                    atomic_write(&to, &serde_json::to_string_pretty(&value)?)?;
                    report.restored_from_backup.push(name);
                }
            }
            RawJsonRead::Missing => {}
        }
    }
    fs::create_dir_all(new_dir)?;
    let stamp = serde_json::json!({
        "from": legacy.display().to_string(),
        "at": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        "copied": report.copied,
    });
    atomic_write(&marker, &serde_json::to_string_pretty(&stamp)?)?;
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            fs::write(dir.path().join(name), body).unwrap();
        }
        dir
    }

    #[test]
    fn copies_known_files_and_ignores_tmp_and_chromium_junk() {
        let legacy = legacy_with(&[
            ("settings.json", "{\"language\":\"de\"}"),
            (
                "session.json",
                "{\"accessToken\":\"t\",\"expiresAt\":1,\"scopes\":[]}",
            ),
            ("stats.json", "{\"totalMinutes\":5}"),
            ("settings.json.123.4.tmp", "{}"),
            ("Local State", "{}"),
        ]);
        let target = tempfile::tempdir().unwrap();
        let report = import_legacy(legacy.path(), target.path())
            .unwrap()
            .unwrap();
        assert_eq!(
            report.copied,
            vec!["settings.json", "session.json", "stats.json"]
        );
        assert!(target.path().join("session.json").exists());
        assert!(!target.path().join("settings.json.123.4.tmp").exists());
        assert!(!target.path().join("Local State").exists());
        // Legacy data stays untouched as a fallback.
        assert!(legacy.path().join("session.json").exists());
    }

    #[test]
    fn runs_only_once_so_logout_is_not_undone() {
        let legacy = legacy_with(&[("session.json", "{\"accessToken\":\"t\"}")]);
        let target = tempfile::tempdir().unwrap();
        assert!(import_legacy(legacy.path(), target.path())
            .unwrap()
            .is_some());
        fs::remove_file(target.path().join("session.json")).unwrap(); // user logs out
        assert_eq!(import_legacy(legacy.path(), target.path()).unwrap(), None);
        assert!(!target.path().join("session.json").exists());
    }

    #[test]
    fn never_overwrites_existing_new_data() {
        let legacy = legacy_with(&[("settings.json", "{\"language\":\"de\"}")]);
        let target = tempfile::tempdir().unwrap();
        fs::write(target.path().join("settings.json"), "{\"language\":\"en\"}").unwrap();
        let report = import_legacy(legacy.path(), target.path())
            .unwrap()
            .unwrap();
        assert!(report.copied.is_empty());
        assert_eq!(
            fs::read_to_string(target.path().join("settings.json")).unwrap(),
            "{\"language\":\"en\"}"
        );
    }

    #[test]
    fn skips_corrupt_legacy_files_but_copies_backup() {
        let legacy = legacy_with(&[
            ("settings.json", ""),
            ("settings.bak.json", "{\"language\":\"de\"}"),
        ]);
        let target = tempfile::tempdir().unwrap();
        let report = import_legacy(legacy.path(), target.path())
            .unwrap()
            .unwrap();
        assert_eq!(report.skipped_corrupt, vec!["settings.json"]);
        assert_eq!(report.restored_from_backup, vec!["settings.json"]);
        assert_eq!(report.copied, vec!["settings.bak.json"]);
        let store =
            super::super::JsonStore::new(target.path(), SETTINGS_FILE, Some(SETTINGS_BACKUP_FILE));
        assert_eq!(store.load(), Some(serde_json::json!({"language": "de"})));
    }

    #[test]
    fn no_legacy_dir_means_nothing_to_do() {
        let target = tempfile::tempdir().unwrap();
        let missing = target.path().join("nope");
        assert_eq!(import_legacy(&missing, target.path()).unwrap(), None);
        assert!(!target.path().join(MARKER_FILE).exists());
    }
}

/// Dry run against a real Electron data folder (read-only; copies into a temp
/// dir): `DROPPILOT_LEGACY_DIR=... cargo test real_legacy -- --ignored --nocapture`
#[cfg(test)]
#[test]
#[ignore]
fn real_legacy_dry_run() {
    let legacy =
        PathBuf::from(std::env::var("DROPPILOT_LEGACY_DIR").expect("set DROPPILOT_LEGACY_DIR"));
    let target = tempfile::tempdir().unwrap();
    let report = import_legacy(&legacy, target.path()).unwrap().unwrap();
    println!("{report:?}");
    let session = super::JsonStore::new(target.path(), SESSION_FILE, None)
        .load()
        .unwrap();
    println!(
        "session keys: {:?}",
        session.as_object().unwrap().keys().collect::<Vec<_>>()
    );
}
