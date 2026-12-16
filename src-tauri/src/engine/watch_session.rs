//! Small watch-session helpers: ports of `buildWatchPingKey`/`countWatchPing`
//! (`useWatchPing.ts`), the auth-error tracker (`useWatchingActions.ts`) and
//! `nextWatchingSince` (`useWatchingSince.ts`).

use super::Watching;

/// Jitter of the ping loop around `stall::WATCH_INTERVAL_MS` (20 s). Symmetric, so on average `WATCH_PINGS_PER_MINUTE` pings take a minute.
pub const WATCH_JITTER_MS: i64 = 2_000;
pub const WATCH_PINGS_PER_MINUTE: u32 = 3;

pub const AUTH_ERROR_WINDOW_MS: i64 = 2 * 60_000;
pub const AUTH_ERROR_MAX_SOFT: u32 = 1;

/// Stable identity of the watched stream (channel, login, stream). The ping loop
/// restarts only when this changes; the game is left out on purpose.
pub fn watch_ping_key(watching: Option<&Watching>) -> String {
    let Some(w) = watching else {
        return String::new();
    };
    let channel_id = w.channel_id.as_deref().unwrap_or(&w.id).trim();
    let login = w.login.as_deref().unwrap_or(&w.name).trim();
    let stream_id = w.stream_id.as_deref().unwrap_or("").trim();
    format!("{channel_id}|{login}|{stream_id}")
}

/// Stats count minutes, not pings: returns (credit a minute?, new counter).
pub fn count_watch_ping(ok_pings_since_credit: u32) -> (bool, u32) {
    let next = ok_pings_since_credit + 1;
    if next >= WATCH_PINGS_PER_MINUTE {
        (true, 0)
    } else {
        (false, next)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuthErrorTracker {
    pub count: u32,
    pub last_at: i64,
}

pub fn update_auth_error_tracker(
    t: AuthErrorTracker,
    now: i64,
    window_ms: i64,
) -> AuthErrorTracker {
    let stale = now - t.last_at > window_ms;
    AuthErrorTracker {
        count: if stale { 0 } else { t.count } + 1,
        last_at: now,
    }
}

/// Log out when there is no token, it expired, or too many soft auth errors.
pub fn should_logout_for_auth_error(
    token: &str,
    expires_at: i64,
    now: i64,
    max_soft: u32,
    count: u32,
) -> bool {
    let expired = expires_at > 0 && expires_at <= now;
    token.is_empty() || expired || count > max_soft
}

/// Engine uptime: start stamped on the inactive → active edge, kept while active
/// (also across channel switches), cleared once inactive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchingSince {
    pub active: bool,
    pub since: Option<i64>,
}

pub fn next_watching_since(active: bool, prev: WatchingSince, now: i64) -> WatchingSince {
    match (active, prev.active) {
        (false, _) => WatchingSince::default(),
        (true, false) => WatchingSince {
            active: true,
            since: Some(now),
        },
        (true, true) => prev,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w() -> Watching {
        Watching {
            id: "chan-1".into(),
            name: "Streamer One".into(),
            game: "Escape from Tarkov".into(),
            login: Some("streamerone".into()),
            channel_id: Some("chan-1".into()),
            stream_id: Some("stream-1".into()),
        }
    }

    #[test]
    fn ping_key() {
        assert_eq!(watch_ping_key(None), "");
        let key = watch_ping_key(Some(&w()));
        assert_eq!(watch_ping_key(Some(&w())), key);
        let other_game = Watching {
            game: "Overwatch".into(),
            ..w()
        };
        assert_eq!(watch_ping_key(Some(&other_game)), key);
        let new_stream = Watching {
            stream_id: Some("stream-2".into()),
            ..w()
        };
        assert_ne!(watch_ping_key(Some(&new_stream)), key);
        let other_channel = Watching {
            channel_id: Some("chan-2".into()),
            login: Some("streamertwo".into()),
            ..w()
        };
        assert_ne!(watch_ping_key(Some(&other_channel)), key);
        let canonical = Watching {
            channel_id: Some("chan-9".into()),
            login: Some("ninelogin".into()),
            ..w()
        };
        let fallback = Watching {
            channel_id: None,
            id: "chan-9".into(),
            login: None,
            name: "ninelogin".into(),
            ..w()
        };
        assert_eq!(
            watch_ping_key(Some(&fallback)),
            watch_ping_key(Some(&canonical))
        );
    }

    #[test]
    fn ping_minutes() {
        let (mut ok, mut minutes) = (0, 0);
        for _ in 0..WATCH_PINGS_PER_MINUTE * 4 {
            let (credit, next) = count_watch_ping(ok);
            ok = next;
            minutes += u32::from(credit);
        }
        assert_eq!((minutes, ok), (4, 0));
        assert_eq!(count_watch_ping(0), (false, 1));
        assert_eq!(count_watch_ping(WATCH_PINGS_PER_MINUTE - 1), (true, 0));
    }

    #[test]
    fn auth_errors() {
        let t = AuthErrorTracker {
            count: 1,
            last_at: 1_000,
        };
        assert_eq!(
            update_auth_error_tracker(t, 1_500, 2_000),
            AuthErrorTracker {
                count: 2,
                last_at: 1_500
            }
        );
        let t = AuthErrorTracker {
            count: 3,
            last_at: 1_000,
        };
        assert_eq!(
            update_auth_error_tracker(t, 4_000, 2_000),
            AuthErrorTracker {
                count: 1,
                last_at: 4_000
            }
        );
        assert!(should_logout_for_auth_error("", 0, 10_000, 1, 1));
        assert!(should_logout_for_auth_error("abc", 5_000, 10_000, 1, 1));
        assert!(should_logout_for_auth_error("abc", 0, 10_000, 1, 2));
        assert!(!should_logout_for_auth_error("abc", 0, 10_000, 2, 1));
    }

    #[test]
    fn watching_since() {
        let start = next_watching_since(true, WatchingSince::default(), 1_000);
        assert_eq!(
            start,
            WatchingSince {
                active: true,
                since: Some(1_000)
            }
        );
        assert_eq!(next_watching_since(true, start, 5_000), start);
        let stopped = next_watching_since(false, start, 9_000);
        assert_eq!(stopped, WatchingSince::default());
        assert_eq!(
            next_watching_since(true, stopped, 8_000),
            WatchingSince {
                active: true,
                since: Some(8_000)
            }
        );
    }
}
