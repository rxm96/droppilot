//! The activity history: what the autopilot did, also while the window was
//! closed. The last `MAX_ENTRIES` events, newest first, kept in `activity.json`
//! and cleared at sign-out. Entries hold raw fields; the UI writes the text.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::alerts::Alert;
use crate::engine::channels::SwitchReason;
use crate::engine::claim::ClaimEvent;
use crate::engine::effects::Notice;

/// Event with one new entry.
pub const ACTIVITY_EVENT: &str = "activity/entry";
pub const MAX_ENTRIES: usize = 50;
/// A watch error fails every ping; the same one within this time is one entry.
const REPEAT_WINDOW_MS: i64 = 10 * 60_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    DropClaimed {
        title: String,
        game: String,
    },
    AutoSwitch {
        reason: SwitchReason,
        from: Option<String>,
        to: String,
    },
    NewDrops {
        count: usize,
        games: Vec<String>,
    },
    WatchError {
        code: Option<String>,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub at: i64,
    #[serde(flatten)]
    pub event: Event,
}

/// The history entry of an engine notice, if it is one.
pub fn event_of(notice: &Notice) -> Option<Event> {
    match notice {
        Notice::Claim(ClaimEvent::Claimed(item)) => Some(Event::DropClaimed {
            title: item.title.clone(),
            game: item.game.clone(),
        }),
        Notice::Alert(Alert::AutoSwitch {
            reason, from, to, ..
        }) => Some(Event::AutoSwitch {
            reason: *reason,
            from: from.clone(),
            to: to.clone(),
        }),
        Notice::Alert(Alert::NewDrops { count, games }) => Some(Event::NewDrops {
            count: *count,
            games: games.clone(),
        }),
        Notice::Alert(Alert::WatchError { code, message }) => Some(Event::WatchError {
            code: code.map(str::to_string),
            message: message.clone(),
        }),
        _ => None,
    }
}

/// The stored list; entries that do not parse are skipped.
pub fn parse(stored: Option<&Value>) -> Vec<Entry> {
    let Some(items) = stored.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut list: Vec<Entry> = items
        .iter()
        .filter_map(|item| serde_json::from_value(item.clone()).ok())
        .collect();
    list.truncate(MAX_ENTRIES);
    list
}

/// Adds `event` at the front and returns the new entry, or `None` when it
/// repeats a watch error of the last `REPEAT_WINDOW_MS`.
pub fn push(list: &mut Vec<Entry>, event: Event, now: i64) -> Option<Entry> {
    if let Event::WatchError { code, message } = &event {
        let repeat = list.iter().any(|e| {
            now.saturating_sub(e.at) < REPEAT_WINDOW_MS
                && matches!(&e.event, Event::WatchError { code: c, message: m }
                    if c == code && (code.is_some() || m == message))
        });
        if repeat {
            return None;
        }
    }
    let id = list
        .iter()
        .map(|e| e.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let entry = Entry { id, at: now, event };
    list.insert(0, entry.clone());
    list.truncate(MAX_ENTRIES);
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn error(code: Option<&str>, message: &str) -> Event {
        Event::WatchError {
            code: code.map(str::to_string),
            message: message.into(),
        }
    }

    fn claimed(title: &str) -> Event {
        Event::DropClaimed {
            title: title.into(),
            game: "G".into(),
        }
    }

    #[test]
    fn newest_first_with_rising_ids_and_a_cap() {
        let mut list = Vec::new();
        for n in 0..(MAX_ENTRIES + 5) {
            push(&mut list, claimed(&n.to_string()), n as i64);
        }
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list[0].id, (MAX_ENTRIES + 5) as u64);
        assert_eq!(list[0].event, claimed(&(MAX_ENTRIES + 4).to_string()));
        assert!(list.windows(2).all(|w| w[0].id > w[1].id));
    }

    #[test]
    fn a_repeated_watch_error_is_one_entry_for_ten_minutes() {
        let mut list = Vec::new();
        assert!(push(&mut list, error(Some("watch.offline"), "a"), 0).is_some());
        assert!(push(&mut list, claimed("x"), 1).is_some());
        assert!(push(&mut list, error(Some("watch.offline"), "b"), 60_000).is_none());
        assert!(push(&mut list, error(Some("gql.failed"), "a"), 60_000).is_some());
        assert!(push(
            &mut list,
            error(Some("watch.offline"), "a"),
            REPEAT_WINDOW_MS
        )
        .is_some());
        // Without a code the message tells errors apart.
        assert!(push(&mut list, error(None, "m"), 0).is_some());
        assert!(push(&mut list, error(None, "m"), 1).is_none());
        assert!(push(&mut list, error(None, "n"), 1).is_some());
    }

    #[test]
    fn stored_form_is_flat_camel_case_and_round_trips() {
        let mut list = Vec::new();
        push(
            &mut list,
            Event::AutoSwitch {
                reason: SwitchReason::Recovery,
                from: Some("Old".into()),
                to: "New".into(),
            },
            7,
        );
        let value = serde_json::to_value(&list).unwrap();
        assert_eq!(
            value,
            json!([{"id": 1, "at": 7, "kind": "auto-switch", "reason": "recovery",
                    "from": "Old", "to": "New"}])
        );
        assert_eq!(parse(Some(&value)), list);
    }

    #[test]
    fn broken_storage_loads_what_it_can() {
        assert_eq!(parse(None), []);
        assert_eq!(parse(Some(&json!({"x": 1}))), []);
        let stored = json!([
            {"id": 2, "at": 5, "kind": "new-drops", "count": 3, "games": ["A"]},
            {"id": 1, "at": 4, "kind": "unknown"},
            "junk",
        ]);
        let list = parse(Some(&stored));
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].event,
            Event::NewDrops {
                count: 3,
                games: vec!["A".into()]
            }
        );
    }

    #[test]
    fn only_history_notices_become_entries() {
        let switch = Notice::Alert(Alert::AutoSwitch {
            at: 1,
            reason: SwitchReason::Offline,
            from: None,
            to: "B".into(),
        });
        assert_eq!(
            event_of(&switch),
            Some(Event::AutoSwitch {
                reason: SwitchReason::Offline,
                from: None,
                to: "B".into(),
            })
        );
        let err = Notice::Alert(Alert::WatchError {
            code: Some("watch.offline"),
            message: "m".into(),
        });
        assert_eq!(event_of(&err), Some(error(Some("watch.offline"), "m")));
        assert_eq!(event_of(&Notice::MinutesEarned(1.0)), None);
        let ending = Notice::Alert(Alert::DropEndingSoon {
            id: "a".into(),
            title: "t".into(),
            remaining_minutes: 3.0,
        });
        assert_eq!(event_of(&ending), None);
    }
}
