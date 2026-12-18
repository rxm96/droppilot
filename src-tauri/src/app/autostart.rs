//! "Start with Windows" (`autoStart` in settings.json), like Electron's
//! `setLoginItemSettings`. Same Run value name as the Electron app
//! (`com.droppilot.app`), so the bridge release takes over the old entry instead
//! of leaving a second one that points at the removed Electron exe. A choice
//! made in Task Manager (StartupApproved) is left alone.

use serde_json::Value;

#[cfg(any(windows, test))]
/// Value name under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub const RUN_VALUE_NAME: &str = "com.droppilot.app";
/// Autostart opens no window, only the tray (Electron used `--start-in-tray`).
pub const HIDDEN_ARG: &str = "--hidden";

/// `autoStart` from settings.json (schema default: off).
pub fn wants_autostart(settings: &Value) -> bool {
    settings
        .get("autoStart")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[cfg(any(windows, test))]
pub fn command_line(exe: &str) -> String {
    format!("\"{exe}\" {HIDDEN_ARG}")
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunChange {
    None,
    Set(String),
    Remove,
}

/// What to do with the Run value, given what is stored now.
#[cfg(any(windows, test))]
pub fn plan(enabled: bool, current: Option<&str>, desired: &str) -> RunChange {
    match (enabled, current) {
        (true, Some(c)) if c == desired => RunChange::None,
        (true, _) => RunChange::Set(desired.to_string()),
        (false, Some(_)) => RunChange::Remove,
        (false, None) => RunChange::None,
    }
}

/// Started by autostart or with `--hidden`: no window, only the tray. Old
/// Electron Run entries pass `--start-in-tray`.
pub fn is_hidden_start<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter()
        .any(|a| a.as_ref() == HIDDEN_ARG || a.as_ref() == "--start-in-tray")
}

/// Applies the setting to the registry (Windows only; elsewhere a no-op). Dev
/// builds and runs on a copy of the data (`DROPPILOT_DATA_DIR`) only with
/// `DROPPILOT_AUTOSTART=1`, so a test never touches the user's real autostart.
pub fn apply(enabled: bool) -> Result<(), String> {
    let test_run = cfg!(debug_assertions) || std::env::var_os("DROPPILOT_DATA_DIR").is_some();
    if test_run && std::env::var("DROPPILOT_AUTOSTART").as_deref() != Ok("1") {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use windows_registry::CURRENT_USER;
        const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let desired = command_line(&exe.to_string_lossy());
        let key = CURRENT_USER.create(RUN_KEY).map_err(|e| e.to_string())?;
        let current = key.get_string(RUN_VALUE_NAME).ok();
        match plan(enabled, current.as_deref(), &desired) {
            RunChange::None => {}
            RunChange::Set(cmd) => key
                .set_string(RUN_VALUE_NAME, &cmd)
                .map_err(|e| e.to_string())?,
            RunChange::Remove => key
                .remove_value(RUN_VALUE_NAME)
                .map_err(|e| e.to_string())?,
        }
    }
    #[cfg(not(windows))]
    let _ = enabled;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const EXE: &str = r"C:\Users\me\AppData\Local\DropPilot\droppilot.exe";

    #[test]
    fn reads_the_setting_with_the_schema_default() {
        assert!(wants_autostart(&json!({"autoStart": true})));
        assert!(!wants_autostart(&json!({"autoStart": "yes"})));
        assert!(!wants_autostart(&Value::Null));
    }

    #[test]
    fn takes_over_the_electron_entry() {
        let old = r#""C:\Users\me\AppData\Local\Programs\DropPilot\DropPilot.exe" --start-in-tray"#;
        let desired = command_line(EXE);
        assert_eq!(
            desired,
            r#""C:\Users\me\AppData\Local\DropPilot\droppilot.exe" --hidden"#
        );
        assert_eq!(
            plan(true, Some(old), &desired),
            RunChange::Set(desired.clone())
        );
        assert_eq!(plan(true, Some(&desired), &desired), RunChange::None);
        assert_eq!(plan(true, None, &desired), RunChange::Set(desired.clone()));
    }

    #[test]
    fn hidden_start_accepts_the_electron_flag() {
        assert!(is_hidden_start(&["droppilot.exe", "--hidden"]));
        assert!(is_hidden_start(&["DropPilot.exe", "--start-in-tray"]));
        assert!(!is_hidden_start(&["droppilot.exe"]));
    }

    #[test]
    fn off_removes_any_entry_and_leaves_none_alone() {
        assert_eq!(plan(false, Some("x"), "y"), RunChange::Remove);
        assert_eq!(plan(false, None, "y"), RunChange::None);
    }
}
