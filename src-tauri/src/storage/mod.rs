//! Durable JSON files.
//!
//! Same on-disk format and the same safety rules as the Electron app:
//! - writes go to a temp file and are renamed over the target, so a reader
//!   never sees a half-written file;
//! - files with a backup mirror (settings, stats) recover from it when the
//!   primary is blank or unparseable, and the broken primary is kept as
//!   `<name>.corrupt` for forensics;
//! - every read-modify-write of one file runs under one lock.

pub mod migrate;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::Value;

pub const SETTINGS_FILE: &str = "settings.json";
pub const SETTINGS_BACKUP_FILE: &str = "settings.bak.json";
pub const SESSION_FILE: &str = "session.json";
pub const STATS_FILE: &str = "stats.json";
pub const STATS_BACKUP_FILE: &str = "stats.bak.json";
pub const ACTIVITY_FILE: &str = "activity.json";

/// Result of reading one persisted JSON file (port of `RawJsonRead`).
#[derive(Debug, PartialEq)]
pub enum RawJsonRead {
    Ok(Value),
    Missing,
    Corrupt,
}

/// Blank or unparseable text (a truncated write, NUL bytes after a power loss)
/// is corrupt, so callers recover from the backup instead of defaults.
pub fn classify_json_text(raw: &str) -> RawJsonRead {
    if raw.trim().is_empty() {
        return RawJsonRead::Corrupt;
    }
    match serde_json::from_str(raw) {
        Ok(value) => RawJsonRead::Ok(value),
        Err(_) => RawJsonRead::Corrupt,
    }
}

pub fn read_raw_json(path: &Path) -> RawJsonRead {
    match fs::read_to_string(path) {
        Ok(raw) => classify_json_text(&raw),
        Err(err) if err.kind() == io::ErrorKind::NotFound => RawJsonRead::Missing,
        Err(_) => RawJsonRead::Corrupt,
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write via temp file + rename (atomic on one volume, replaces on Windows too).
pub fn atomic_write(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.{}.tmp", std::process::id(), n));
    let tmp = PathBuf::from(tmp);
    // Flush the temp file before the rename: otherwise the rename can reach
    // the disk first and a power loss leaves a file of NUL bytes.
    let written = fs::File::create(&tmp).and_then(|mut file| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()
    });
    if let Err(err) = written.and_then(|_| fs::rename(&tmp, path)) {
        // Don't leave the temp file behind (the Electron app leaked these).
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// One JSON file, optionally mirrored to a backup, with serialized access.
pub struct JsonStore {
    primary: PathBuf,
    backup: Option<PathBuf>,
    lock: Mutex<()>,
}

impl JsonStore {
    pub fn new(dir: &Path, file: &str, backup: Option<&str>) -> Self {
        Self {
            primary: dir.join(file),
            backup: backup.map(|b| dir.join(b)),
            lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.primary
    }

    /// The stored value, or `None` when there is nothing usable (callers then
    /// apply their defaults, as the Electron loaders do).
    pub fn load(&self) -> Option<Value> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.load_unlocked()
    }

    fn load_unlocked(&self) -> Option<Value> {
        match read_raw_json(&self.primary) {
            RawJsonRead::Ok(value) => Some(value),
            RawJsonRead::Missing => None,
            RawJsonRead::Corrupt => {
                let backup = self.backup.as_ref()?;
                let mut corrupt = self.primary.as_os_str().to_owned();
                corrupt.push(".corrupt");
                let _ = fs::rename(&self.primary, PathBuf::from(corrupt));
                match read_raw_json(backup) {
                    RawJsonRead::Ok(value) => {
                        if let Ok(text) = serde_json::to_string_pretty(&value) {
                            let _ = atomic_write(&self.primary, &text);
                        }
                        Some(value)
                    }
                    _ => None,
                }
            }
        }
    }

    pub fn save(&self, value: &Value) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.save_unlocked(value)
    }

    fn save_unlocked(&self, value: &Value) -> io::Result<()> {
        let text = serde_json::to_string_pretty(value)?;
        atomic_write(&self.primary, &text)?;
        if let Some(backup) = &self.backup {
            // Best effort, like the Electron mirror write.
            let _ = atomic_write(backup, &text);
        }
        Ok(())
    }

    /// Serialized read-modify-write. `update` returns the next value, or
    /// `None` to leave the file alone. Unchanged values are not written.
    pub fn mutate<F>(&self, update: F) -> io::Result<Option<Value>>
    where
        F: FnOnce(Option<Value>) -> Option<Value>,
    {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let existing = self.load_unlocked();
        let Some(next) = update(existing.clone()) else {
            return Ok(existing);
        };
        if existing.as_ref() != Some(&next) {
            self.save_unlocked(&next)?;
        }
        Ok(Some(next))
    }

    pub fn clear(&self) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        match fs::remove_file(&self.primary) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_blank_and_garbage_as_corrupt() {
        assert_eq!(classify_json_text("   \n"), RawJsonRead::Corrupt);
        assert_eq!(classify_json_text("\0\0\0"), RawJsonRead::Corrupt);
        assert_eq!(classify_json_text("{\"a\":"), RawJsonRead::Corrupt);
        assert_eq!(
            classify_json_text("{\"a\":1}"),
            RawJsonRead::Ok(json!({"a": 1}))
        );
    }

    #[test]
    fn missing_file_loads_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonStore::new(dir.path(), "x.json", Some("x.bak.json"));
        assert_eq!(store.load(), None);
    }

    #[test]
    fn save_writes_primary_and_backup_without_leaking_tmp_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonStore::new(dir.path(), "x.json", Some("x.bak.json"));
        store.save(&json!({"v": 1})).unwrap();
        assert_eq!(store.load(), Some(json!({"v": 1})));
        assert_eq!(
            read_raw_json(&dir.path().join("x.bak.json")),
            RawJsonRead::Ok(json!({"v": 1}))
        );
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[test]
    fn corrupt_primary_recovers_from_backup_and_keeps_evidence() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x.json"), "{\"trunc").unwrap();
        fs::write(dir.path().join("x.bak.json"), "{\"v\": 2}").unwrap();
        let store = JsonStore::new(dir.path(), "x.json", Some("x.bak.json"));
        assert_eq!(store.load(), Some(json!({"v": 2})));
        assert!(dir.path().join("x.json.corrupt").exists());
        assert_eq!(
            read_raw_json(&dir.path().join("x.json")),
            RawJsonRead::Ok(json!({"v": 2}))
        );
    }

    #[test]
    fn corrupt_without_backup_loads_none() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("s.json"), "").unwrap();
        let store = JsonStore::new(dir.path(), "s.json", None);
        assert_eq!(store.load(), None);
    }

    #[test]
    fn mutate_skips_unchanged_and_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonStore::new(dir.path(), "s.json", None);
        assert_eq!(store.mutate(|_| None).unwrap(), None);
        assert!(!store.path().exists());
        store.mutate(|_| Some(json!({"t": "a"}))).unwrap();
        let before = fs::metadata(store.path()).unwrap().modified().unwrap();
        store.mutate(|cur| cur).unwrap();
        assert_eq!(
            fs::metadata(store.path()).unwrap().modified().unwrap(),
            before
        );
        store.clear().unwrap();
        store.clear().unwrap();
        assert_eq!(store.load(), None);
    }
}
