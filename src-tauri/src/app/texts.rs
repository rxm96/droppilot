//! The texts Rust shows itself (notifications, the tray), in the app's language.
//! They are the UI's own: `build.rs` copies them from `src/shared/locales`.

use serde_json::Value;

/// Language code → its (key, text) pairs.
const TEXTS: &[(&str, &[(&str, &str)])] = include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// The `language` setting. As in the UI, anything else is the schema default, German.
pub fn language(settings: &Value) -> &'static str {
    let saved = settings["language"].as_str().unwrap_or_default();
    TEXTS
        .iter()
        .map(|(code, _)| *code)
        .find(|code| *code == saved)
        .unwrap_or("de")
}

/// The text for `key`. English where the language lacks it, as in the UI.
pub fn get(language: &str, key: &'static str) -> &'static str {
    let find = |language: &str| {
        let (_, texts) = TEXTS.iter().find(|(code, _)| *code == language)?;
        let (_, text) = texts.iter().find(|(known, _)| *known == key)?;
        Some(*text)
    };
    find(language).or_else(|| find("en")).unwrap_or(key)
}

/// `get` with the `{name}` placeholders filled from `vars`.
pub fn fill(language: &str, key: &'static str, vars: &[(&str, &str)]) -> String {
    let mut rest = get(language, key);
    let mut filled = String::new();
    while let Some(open) = rest.find('{') {
        filled.push_str(&rest[..open]);
        rest = &rest[open..];
        let var = rest.find('}').and_then(|close| {
            let (_, value) = vars.iter().find(|(name, _)| *name == &rest[1..close])?;
            Some((close, value))
        });
        match var {
            Some((close, value)) => {
                filled.push_str(value);
                rest = &rest[close + 1..];
            }
            None => {
                filled.push('{');
                rest = &rest[1..];
            }
        }
    }
    filled + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every key Rust asks for, see `alerts.rs` and the tray in `main.rs`.
    const KEYS: [&str; 22] = [
        "alerts.title.dropClaimed",
        "alerts.title.dropEndingSoon",
        "alerts.body.dropEndingSoon",
        "alerts.title.watchError",
        "alerts.title.autoSwitch",
        "alerts.body.unknownStream",
        "alerts.title.newDrops",
        "alerts.body.newDrops",
        "alerts.body.multipleGames",
        "alerts.title.updateAvailable",
        "alerts.body.updateAvailable",
        "alerts.title.updateReady",
        "alerts.body.updateReady",
        "error.gql.failed",
        "error.watch.missing_ids",
        "error.watch.missing_login",
        "error.watch.offline",
        "error.watch.ping_failed",
        "overview.needsYou.session.body",
        "overview.needsYou.session.title",
        "tray.open",
        "tray.quit",
    ];

    #[test]
    fn every_language_has_every_text() {
        assert!(TEXTS.len() >= 9);
        for (language, texts) in TEXTS {
            for key in KEYS {
                assert!(
                    texts.iter().any(|(known, _)| *known == key),
                    "{language} lacks {key}"
                );
            }
        }
    }

    #[test]
    fn the_language_is_the_saved_one_or_german() {
        assert_eq!(language(&json!({"language": "en"})), "en");
        assert_eq!(language(&json!({"language": "pt-BR"})), "pt-BR");
        assert_eq!(language(&json!({"language": "xx"})), "de");
        assert_eq!(language(&Value::Null), "de");
    }

    #[test]
    fn unknown_texts_fall_back() {
        assert_eq!(get("xx", "tray.quit"), "Quit");
        assert_eq!(get("en", "no.such.key"), "no.such.key");
    }

    #[test]
    fn placeholders_are_filled_once() {
        let vars = [("count", "7"), ("games", "{count} A")];
        assert_eq!(
            fill("en", "alerts.body.newDrops", &vars),
            "7 new drops for {count} A"
        );
        assert_eq!(
            fill("en", "alerts.body.newDrops", &[]),
            "{count} new drops for {games}"
        );
    }
}
