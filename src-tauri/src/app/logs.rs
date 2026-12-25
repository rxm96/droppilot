//! Engine decisions (channel switches, stall recovery, cooldowns) for debugging.
//! They go to the open window as `main-log` (the Debug view) and into `logs/engine.log` in the data folder,
//! so a Windows test run can be sent in. The file is capped: past `MAX_BYTES`
//! it moves to `engine.old.log` (one generation kept). Engine logs carry no
//! tokens, only game/channel names and numbers.
//!
//! Errors of the app shell (window, import of version 4 data, autostart, alerts,
//! updates) go into the same file through `note`: the release build has no
//! console, so a line printed to stderr is lost there.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{json, Value};

use crate::engine::effects::EngineLog;

pub const MAIN_LOG_EVENT: &str = "main-log";
pub const MAX_BYTES: u64 = 1024 * 1024;

pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// Where `note` writes; set once at startup (`init`).
static NOTE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Tells `note` where the log folder is. Notes before this only reach stderr.
pub fn init(data_dir: &Path) {
    let _ = NOTE_DIR.set(log_dir(data_dir));
}

fn local_time(at_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at_ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_default()
}

/// One line of the app shell: local time, `[scope]`, message on a single line.
pub fn note_line(at_ms: i64, scope: &str, message: &str) -> String {
    let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{} [{scope}] {message}\n", local_time(at_ms))
}

/// Records something outside the engine that a bug report needs: a failed
/// notification, webhook, update check or autostart change. Goes to stderr for
/// dev runs and to `engine.log`. Never pass a webhook URL or a token.
pub fn note(scope: &str, message: impl std::fmt::Display) {
    let message = message.to_string();
    eprintln!("[{scope}] {message}");
    if let Some(dir) = NOTE_DIR.get() {
        let now = chrono::Utc::now().timestamp_millis();
        let _ = append(dir, &note_line(now, scope, &message), MAX_BYTES);
    }
}

/// One line: local time, message, data (compact JSON).
pub fn format_line(at_ms: i64, log: &EngineLog) -> String {
    let time = local_time(at_ms);
    if log.data.is_null() {
        format!("{time} {}\n", log.message)
    } else {
        format!("{time} {} {}\n", log.message, log.data)
    }
}

/// The `main-log` payload the renderer prints (`{ scope, args }`).
pub fn main_log_payload(log: &EngineLog) -> Value {
    if log.data.is_null() {
        json!({"scope": "engine", "args": [log.message]})
    } else {
        json!({"scope": "engine", "args": [log.message, log.data]})
    }
}

/// Appends lines to `engine.log`, rotating once it is past `max_bytes`.
/// A rotation that fails (another program holds a file open) is tried again
/// with the next lines; until then the file grows past the cap.
pub fn append(dir: &Path, lines: &str, max_bytes: u64) -> std::io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let path = dir.join("engine.log");
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) >= max_bytes {
        let _ = fs::rename(&path, dir.join("engine.old.log"));
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?
        .write_all(lines.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(message: &'static str, data: Value) -> EngineLog {
        EngineLog { message, data }
    }

    #[test]
    fn payload_matches_the_electron_shape() {
        assert_eq!(
            main_log_payload(&log("stall: switch", json!({"to": "x"}))),
            json!({"scope": "engine", "args": ["stall: switch", {"to": "x"}]})
        );
        assert_eq!(
            main_log_payload(&log("idle", Value::Null)),
            json!({"scope": "engine", "args": ["idle"]})
        );
    }

    #[test]
    fn lines_end_with_the_data() {
        let line = format_line(0, &log("cooldown", json!({"game": "A"})));
        assert!(line.ends_with(" cooldown {\"game\":\"A\"}\n"), "{line}");
    }

    #[test]
    fn notes_are_one_line_with_time_and_scope() {
        let line = note_line(0, "update", "check failed:\n  GitHub API 503");
        assert!(
            line.ends_with(" [update] check failed: GitHub API 503\n"),
            "{line}"
        );
        assert_eq!(line.matches('\n').count(), 1);
        // Same time format as the engine's lines.
        let engine = format_line(0, &log("idle", Value::Null));
        assert_eq!(line.split(" [").next(), engine.strip_suffix(" idle\n"));
    }

    #[test]
    fn rotates_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        append(dir.path(), "aaaa\n", 8).unwrap();
        append(dir.path(), "bbbb\n", 8).unwrap();
        append(dir.path(), "cccc\n", 8).unwrap();
        let cur = fs::read_to_string(dir.path().join("engine.log")).unwrap();
        let old = fs::read_to_string(dir.path().join("engine.old.log")).unwrap();
        assert_eq!(old, "aaaa\nbbbb\n");
        assert_eq!(cur, "cccc\n");
        append(dir.path(), "", 8).unwrap();
    }

    #[test]
    fn keeps_writing_when_the_rotation_fails() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in the way: the rename fails on every system.
        fs::create_dir_all(dir.path().join("engine.old.log").join("in-use")).unwrap();
        append(dir.path(), "aaaaaaaa\n", 8).unwrap();
        append(dir.path(), "bbbb\n", 8).unwrap();
        let cur = fs::read_to_string(dir.path().join("engine.log")).unwrap();
        assert_eq!(cur, "aaaaaaaa\nbbbb\n");
    }
}
