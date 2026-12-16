//! Port of `clientProfile.ts` (login fix branch): which Twitch client a session
//! talks as. A token only works with the client id it was issued to, so the id
//! is stored with the session and every request for that session uses it.
//!
//! Since December 2026 Twitch rejects the Android client on the device-code
//! endpoint, so new logins use the TV client. Sessions without a `clientId`
//! were issued to the Android client and keep using it.

pub const ANDROID_CLIENT_ID: &str = "kd1unb4b3q4t58fwlpcbzcbnm76a8fp";
pub const TV_CLIENT_ID: &str = "ue6666qo983tsx6so1t0vnawi233wa";
pub const WEB_CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";

pub const TV_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 7.1; Smart Box C1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";

const ANDROID_USER_AGENTS: &[&str] = &[
    "Dalvik/2.1.0 (Linux; U; Android 16; SM-S911B Build/TP1A.220624.014) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 16; SM-S938B Build/BP2A.250605.031) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; Android 16; SM-X716N Build/UP1A.231005.007) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 15; SM-G990B Build/AP3A.240905.015.A2) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 15; SM-G970F Build/AP3A.241105.008) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 15; SM-A566E Build/AP3A.240905.015.A2) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 14; SM-X306B Build/UP1A.231005.007) tv.twitch.android.app/31.8.0/3108006",
];

pub const ACTIVATE_URL: &str = "https://www.twitch.tv/activate";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientProfile {
    pub client_id: String,
    pub user_agent: String,
    /// Only the web client needs a Client-Integrity token for GQL.
    pub requires_integrity: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ProfileEnv {
    /// `TWITCH_CLIENT_ID` override.
    pub client_id_override: Option<String>,
    /// `TWITCH_WEB_USER_AGENT` override.
    pub user_agent_override: Option<String>,
    /// User agent for the Android client and unauthenticated stream fetches.
    pub android_user_agent: String,
}

impl ProfileEnv {
    /// Reads the overrides from the environment and picks one Android user
    /// agent for the whole process (stable, like the Electron app).
    pub fn from_env() -> Self {
        let non_empty = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let pick = uuid::Uuid::new_v4().as_bytes()[0] as usize % ANDROID_USER_AGENTS.len();
        let ua_override = non_empty("TWITCH_WEB_USER_AGENT");
        Self {
            client_id_override: non_empty("TWITCH_CLIENT_ID"),
            android_user_agent: ua_override
                .clone()
                .unwrap_or_else(|| ANDROID_USER_AGENTS[pick].to_string()),
            user_agent_override: ua_override,
        }
    }
}

/// Client id a new login requests its token for.
pub fn login_client_id(env: &ProfileEnv) -> String {
    env.client_id_override
        .clone()
        .unwrap_or_else(|| TV_CLIENT_ID.to_string())
}

pub fn profile_for_client_id(client_id: &str, env: &ProfileEnv) -> ClientProfile {
    let default_ua = if client_id == TV_CLIENT_ID {
        TV_USER_AGENT.to_string()
    } else {
        env.android_user_agent.clone()
    };
    ClientProfile {
        client_id: client_id.to_string(),
        user_agent: env.user_agent_override.clone().unwrap_or(default_ua),
        requires_integrity: client_id == WEB_CLIENT_ID,
    }
}

/// Profile for a stored session; sessions without a client id are Android-era.
pub fn profile_for_session(stored_client_id: Option<&str>, env: &ProfileEnv) -> ClientProfile {
    let id = stored_client_id
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env.client_id_override.clone())
        .unwrap_or_else(|| ANDROID_CLIENT_ID.to_string());
    profile_for_client_id(&id, env)
}

/// The page the login window opens, with the code prefilled when Twitch left it out.
pub fn activation_url(
    verification_uri: Option<&str>,
    user_code: Option<&str>,
    fallback: &str,
) -> String {
    let mut url = verification_uri
        .filter(|s| !s.is_empty())
        .and_then(|u| url::Url::parse(u).ok())
        .or_else(|| url::Url::parse(fallback).ok());
    let Some(u) = url.as_mut() else {
        return fallback.to_string();
    };
    if let Some(code) = user_code.filter(|c| !c.is_empty()) {
        if !u.query_pairs().any(|(k, _)| k == "device-code") {
            u.query_pairs_mut().append_pair("device-code", code);
        }
    }
    u.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> ProfileEnv {
        ProfileEnv {
            android_user_agent: "Dalvik/2.1.0 test".into(),
            ..Default::default()
        }
    }

    #[test]
    fn logs_in_with_tv_client_unless_overridden() {
        assert_eq!(login_client_id(&env()), TV_CLIENT_ID);
        let e = ProfileEnv {
            client_id_override: Some("custom".into()),
            ..env()
        };
        assert_eq!(login_client_id(&e), "custom");
    }

    #[test]
    fn old_sessions_stay_on_android() {
        let p = profile_for_session(None, &env());
        assert_eq!(p.client_id, ANDROID_CLIENT_ID);
        assert_eq!(p.user_agent, "Dalvik/2.1.0 test");
        assert!(!p.requires_integrity);
    }

    #[test]
    fn stored_client_wins_and_picks_matching_ua() {
        let p = profile_for_session(Some(TV_CLIENT_ID), &env());
        assert_eq!(p.client_id, TV_CLIENT_ID);
        assert_eq!(p.user_agent, TV_USER_AGENT);
        let e = ProfileEnv {
            client_id_override: Some("other".into()),
            ..env()
        };
        assert_eq!(
            profile_for_session(Some(TV_CLIENT_ID), &e).client_id,
            TV_CLIENT_ID
        );
        let e = ProfileEnv {
            user_agent_override: Some("UA".into()),
            ..env()
        };
        assert_eq!(profile_for_session(Some(TV_CLIENT_ID), &e).user_agent, "UA");
    }

    #[test]
    fn only_web_client_needs_integrity() {
        assert!(profile_for_session(Some(WEB_CLIENT_ID), &env()).requires_integrity);
        assert!(!profile_for_session(None, &env()).requires_integrity);
    }

    #[test]
    fn activation_url_prefills_code() {
        let f = ACTIVATE_URL;
        assert_eq!(
            activation_url(Some("https://www.twitch.tv/activate"), Some("ABCD1234"), f),
            "https://www.twitch.tv/activate?device-code=ABCD1234"
        );
        assert_eq!(
            activation_url(
                Some("https://www.twitch.tv/activate?device-code=XYZ"),
                Some("ABCD1234"),
                f
            ),
            "https://www.twitch.tv/activate?device-code=XYZ"
        );
        assert_eq!(
            activation_url(None, Some("ABCD1234"), f),
            "https://www.twitch.tv/activate?device-code=ABCD1234"
        );
        assert_eq!(activation_url(Some("not a url"), None, f), f);
    }
}
