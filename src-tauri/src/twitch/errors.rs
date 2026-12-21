//! Errors of the Twitch layer. The codes match `src/shared/errorCodes.ts`.

use std::fmt;

/// Error codes the UI translates (`toErrorKey`). Same strings as the TS app.
pub mod codes {
    pub const GQL_FAILED: &str = "gql.failed";
    pub const WATCH_MISSING_LOGIN: &str = "watch.missing_login";
    pub const WATCH_OFFLINE: &str = "watch.offline";
    pub const WATCH_MISSING_IDS: &str = "watch.missing_ids";
    pub const WATCH_PING_FAILED: &str = "watch.ping_failed";
    pub const GAME_SLUG_MISSING: &str = "game.slug_missing";
    pub const CLAIM_MISSING_ID: &str = "claim.missing_id";
    pub const CLAIM_FAILED: &str = "claim.failed";
    pub const PROFILE_FETCH_FAILED: &str = "profile.fetch_failed";
    pub const AUTH_LOGIN_CANCELLED: &str = "auth.login_cancelled";
    pub const AUTH_LOGIN_TIMED_OUT: &str = "auth.login_timed_out";
    pub const AUTH_LOGIN_FAILED: &str = "auth.login_failed";
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TwitchError {
    /// Not logged in, or Twitch answered 401. The UI logs the user out on this.
    Auth {
        message: String,
        status: Option<u16>,
    },
    /// A known failure with a translatable code.
    Service { code: &'static str, message: String },
    /// Anything else (network, unexpected HTTP status, GQL errors).
    Other(String),
}

impl TwitchError {
    pub fn not_logged_in() -> Self {
        Self::Auth {
            message: "Not logged in".into(),
            status: None,
        }
    }
    pub fn unauthorized() -> Self {
        Self::Auth {
            message: "Unauthorized".into(),
            status: Some(401),
        }
    }
    pub fn service(code: &'static str, message: impl Into<String>) -> Self {
        Self::Service {
            code,
            message: message.into(),
        }
    }
    pub fn is_auth(&self) -> bool {
        matches!(self, Self::Auth { .. })
    }
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Service { code, .. } => Some(code),
            _ => None,
        }
    }
}

impl fmt::Display for TwitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auth { message, .. } => f.write_str(message),
            Self::Service { message, .. } => f.write_str(message),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TwitchError {}

impl From<reqwest::Error> for TwitchError {
    fn from(err: reqwest::Error) -> Self {
        Self::Other(err.to_string())
    }
}

pub type TwitchResult<T> = Result<T, TwitchError>;
