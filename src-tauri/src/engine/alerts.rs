//! What is worth telling the user, found by comparing the engine state between
//! steps (port of `useAlertEffects.ts`). Lives here and not in the UI, so it
//! also works while the window is closed. Whether and where an alert is sent is
//! up to the app layer (`app/alerts.rs`).

use std::collections::HashSet;

use super::channels::SwitchReason;
use super::state::{Derived, EngineState};

#[derive(Debug, Clone, PartialEq)]
pub enum Alert {
    DropClaimed {
        title: String,
        game: String,
    },
    DropEndingSoon {
        id: String,
        title: String,
        remaining_minutes: f64,
    },
    WatchError {
        code: Option<&'static str>,
        message: String,
    },
    AutoSwitch {
        at: i64,
        reason: SwitchReason,
        from: Option<String>,
        to: String,
    },
    NewDrops {
        count: usize,
        games: Vec<String>,
    },
}

/// Highest value of the "minutes before end" setting.
const MAX_ENDING_MINUTES: f64 = 60.0;

#[derive(Debug, Default)]
pub struct AlertTracker {
    /// Drop ids of the last inventory; `None` until there is one to compare with.
    known_drops: Option<HashSet<String>>,
    seen_fetch_at: Option<i64>,
    seen_switch_at: Option<i64>,
    /// Next ping time of the last reported error: every failed ping moves it.
    seen_error_at: Option<i64>,
    /// Active drop and its whole minutes left, to report each minute once.
    seen_ending: Option<(String, i64)>,
}

impl AlertTracker {
    pub fn observe(&mut self, s: &EngineState, d: &Derived) -> Vec<Alert> {
        let mut out = Vec::new();
        out.extend(self.new_drops(s));
        out.extend(self.watch_error(s));
        out.extend(self.auto_switch(s));
        out.extend(self.ending_soon(s, d));
        out
    }

    fn new_drops(&mut self, s: &EngineState) -> Option<Alert> {
        if !s.is_linked() {
            // Another account may log in next; its drops are not "new".
            self.known_drops = None;
            self.seen_fetch_at = None;
            return None;
        }
        if !s.inventory_ready() || s.inventory_fetched_at == self.seen_fetch_at {
            return None;
        }
        self.seen_fetch_at = s.inventory_fetched_at;
        let items = s.inventory_items();
        let ids = items.iter().map(|i| i.id.clone()).collect();
        let known = self
            .known_drops
            .replace(ids)
            .filter(|known| !known.is_empty())?;
        let mut count = 0;
        let mut games: Vec<String> = Vec::new();
        for item in items.iter().filter(|i| !known.contains(&i.id)) {
            count += 1;
            if !item.game.is_empty() && !games.contains(&item.game) {
                games.push(item.game.clone());
            }
        }
        (count > 0).then_some(Alert::NewDrops { count, games })
    }

    fn watch_error(&mut self, s: &EngineState) -> Option<Alert> {
        let Some(message) = &s.watch_stats.last_error else {
            self.seen_error_at = None;
            return None;
        };
        if self.seen_error_at.replace(s.watch_stats.next_at) == Some(s.watch_stats.next_at) {
            return None;
        }
        Some(Alert::WatchError {
            code: s.watch_stats.last_error_code,
            message: message.clone(),
        })
    }

    fn auto_switch(&mut self, s: &EngineState) -> Option<Alert> {
        let info = s.channels.auto_switch.as_ref()?;
        if self.seen_switch_at.replace(info.at) == Some(info.at) {
            return None;
        }
        Some(Alert::AutoSwitch {
            at: info.at,
            reason: info.reason,
            from: info.from.as_ref().map(|c| c.name.clone()),
            to: info.to.name.clone(),
        })
    }

    fn ending_soon(&mut self, s: &EngineState, d: &Derived) -> Option<Alert> {
        s.watching.as_ref()?;
        let drop = d.target.active_drop_info.as_ref()?;
        let left = drop.remaining_minutes;
        if left <= 0.0 || left > MAX_ENDING_MINUTES {
            return None;
        }
        let key = (drop.id.clone(), left.floor() as i64);
        if self.seen_ending.as_ref() == Some(&key) {
            return None;
        }
        self.seen_ending = Some(key);
        Some(Alert::DropEndingSoon {
            id: drop.id.clone(),
            title: drop.title.clone(),
            remaining_minutes: left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::inventory::InventoryState;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::stall::ActiveDropInfo;
    use crate::engine::state::{derive, AuthStatus, AutoSwitchInfo, ChannelRef, EngineSettings};
    use crate::engine::Watching;
    use serde_json::json;

    fn state() -> EngineState {
        let mut s = EngineState::new(EngineSettings::default());
        s.auth = AuthStatus::Ok;
        s
    }

    fn fetched(s: &mut EngineState, at: i64, drops: &[(&str, &str)]) {
        s.inventory = InventoryState::Ready {
            items: drops
                .iter()
                .map(|(id, game)| raw_item(json!({"id": id, "game": game, "title": id})))
                .collect(),
        };
        s.inventory_fetched_at = Some(at);
    }

    fn observe(t: &mut AlertTracker, s: &EngineState) -> Vec<Alert> {
        t.observe(s, &derive(s, 0))
    }

    #[test]
    fn new_drops_are_told_once_and_never_for_the_first_inventory() {
        let (mut t, mut s) = (AlertTracker::default(), state());
        fetched(&mut s, 1, &[("a", "A")]);
        assert_eq!(observe(&mut t, &s), []);
        fetched(&mut s, 2, &[("a", "A"), ("b", "B"), ("c", "B")]);
        let expected = Alert::NewDrops {
            count: 2,
            games: vec!["B".into()],
        };
        assert_eq!(observe(&mut t, &s), [expected]);
        assert_eq!(observe(&mut t, &s), []);
    }

    #[test]
    fn another_account_starts_fresh() {
        let (mut t, mut s) = (AlertTracker::default(), state());
        fetched(&mut s, 1, &[("a", "A")]);
        observe(&mut t, &s);
        s.auth = AuthStatus::Unknown;
        observe(&mut t, &s);
        s.auth = AuthStatus::Ok;
        fetched(&mut s, 2, &[("z", "Z")]);
        assert_eq!(observe(&mut t, &s), []);
    }

    #[test]
    fn every_failed_ping_is_one_alert() {
        let (mut t, mut s) = (AlertTracker::default(), state());
        s.watch_stats.last_error = Some("offline".into());
        s.watch_stats.last_error_code = Some("watch.offline");
        s.watch_stats.next_at = 10;
        let expected = Alert::WatchError {
            code: Some("watch.offline"),
            message: "offline".into(),
        };
        assert_eq!(observe(&mut t, &s), std::slice::from_ref(&expected));
        assert_eq!(observe(&mut t, &s), []);
        s.watch_stats.next_at = 20;
        assert_eq!(observe(&mut t, &s), [expected]);
    }

    #[test]
    fn a_switch_is_told_once() {
        let (mut t, mut s) = (AlertTracker::default(), state());
        let channel = |name: &str| ChannelRef {
            id: name.into(),
            name: name.into(),
        };
        s.channels.auto_switch = Some(AutoSwitchInfo {
            at: 5,
            reason: SwitchReason::Offline,
            from: Some(channel("Old")),
            to: channel("New"),
        });
        let expected = Alert::AutoSwitch {
            at: 5,
            reason: SwitchReason::Offline,
            from: Some("Old".into()),
            to: "New".into(),
        };
        assert_eq!(observe(&mut t, &s), [expected]);
        assert_eq!(observe(&mut t, &s), []);
    }

    #[test]
    fn ending_soon_needs_a_watched_drop_in_its_last_hour() {
        let (mut t, mut s) = (AlertTracker::default(), state());
        let mut d = derive(&s, 0);
        let left = |minutes: f64| {
            Some(ActiveDropInfo {
                id: "a".into(),
                title: "Hat".into(),
                required_minutes: 120.0,
                earned_minutes: 0.0,
                virtual_earned: 0.0,
                remaining_minutes: minutes,
                eta: None,
                progress_anchor_at: None,
                drop_instance_id: None,
                campaign_id: None,
                allowed_channel_ids: None,
                allowed_channel_logins: None,
            })
        };
        d.target.active_drop_info = left(4.5);
        assert_eq!(t.observe(&s, &d), []);
        s.watching = Some(Watching::default());
        assert_eq!(t.observe(&s, &d).len(), 1);
        assert_eq!(t.observe(&s, &d), []);
        d.target.active_drop_info = left(3.9);
        assert_eq!(t.observe(&s, &d).len(), 1);
        for minutes in [0.0, 61.0] {
            d.target.active_drop_info = left(minutes);
            assert_eq!(t.observe(&s, &d), []);
        }
    }
}
