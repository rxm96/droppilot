//! The HTTP side of the login (Twitch device codes).
//! The login window itself (open twitch.tv/activate, read its cookies, close
//! it) belongs to the app layer; it calls [`DeviceLogin`] around that window.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::client::{TOKEN_URL, VALIDATE_URL};
use super::errors::{codes, TwitchError, TwitchResult};
use super::js::{now_ms, str_at};
use super::profile::{activation_url, login_client_id, ProfileEnv, ACTIVATE_URL};
use super::session::{SessionData, SessionStore};

pub const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    #[serde(default)]
    pub verification_uri: Option<String>,
    pub expires_in: i64,
    pub interval: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TokenGrant {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PollStep {
    Done(TokenGrant),
    Pending,
    /// Poll more slowly from now on (`next_poll_interval`).
    SlowDown,
    /// Carries one of the `auth.login_*` codes.
    Failed(TwitchError),
}

/// What a `slow_down` answer adds to the poll interval (RFC 8628, section 3.5).
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// The wait before the next poll. After `slow_down` it grows by 5 s and stays
/// that long for all later polls; every other answer leaves it as it is.
pub fn next_poll_interval(current: Duration, step: &PollStep) -> Duration {
    match step {
        PollStep::SlowDown => current + SLOW_DOWN_STEP,
        _ => current,
    }
}

/// Interprets one answer of the token endpoint while polling.
pub fn classify_token_response(status: u16, body: &str) -> PollStep {
    let data: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if status == 200 {
        let Some(access) = str_at(&data, &["access_token"]).filter(|s| !s.is_empty()) else {
            return PollStep::Failed(TwitchError::service(
                codes::AUTH_LOGIN_FAILED,
                "Login failed: missing access token",
            ));
        };
        return PollStep::Done(TokenGrant {
            access_token: access.to_string(),
            refresh_token: str_at(&data, &["refresh_token"]).map(str::to_string),
            expires_in: data
                .get("expires_in")
                .and_then(Value::as_i64)
                .unwrap_or(4 * 60 * 60),
            scopes: data
                .get("scope")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    if status == 400 {
        // Twitch sometimes puts the reason in `message` instead of `error`.
        let err = str_at(&data, &["error"])
            .or_else(|| str_at(&data, &["message"]))
            .unwrap_or("unknown_error");
        return match err {
            "authorization_pending" => PollStep::Pending,
            "slow_down" => PollStep::SlowDown,
            "expired_token" => PollStep::Failed(TwitchError::service(
                codes::AUTH_LOGIN_TIMED_OUT,
                "Device code expired",
            )),
            "access_denied" => PollStep::Failed(TwitchError::service(
                codes::AUTH_LOGIN_CANCELLED,
                "Login denied (access_denied)",
            )),
            other => PollStep::Failed(TwitchError::service(
                codes::AUTH_LOGIN_FAILED,
                format!(
                    "Login failed: {other}: {}",
                    str_at(&data, &["message"]).unwrap_or("")
                ),
            )),
        };
    }
    if (200..300).contains(&status) {
        return PollStep::Pending;
    }
    PollStep::Failed(TwitchError::service(
        codes::AUTH_LOGIN_FAILED,
        format!("Login failed: {status} {body}"),
    ))
}

/// The cookie header saved with a new login: the window's twitch.tv cookies,
/// then `auth-token` and `login` (same order as the Electron app).
pub fn login_cookie_header(
    window_cookies: &[(String, String)],
    access_token: &str,
    login: Option<&str>,
) -> String {
    let mut map: Vec<(String, String)> = Vec::new();
    for (k, v) in window_cookies {
        match map.iter_mut().find(|(key, _)| key == k) {
            Some(slot) => slot.1 = v.clone(),
            None => map.push((k.clone(), v.clone())),
        }
    }
    let mut parts: Vec<String> = map.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    parts.push(format!("auth-token={access_token}"));
    if let Some(login) = login.filter(|l| !l.is_empty()) {
        parts.push(format!("login={login}"));
    }
    parts.join("; ")
}

pub struct DeviceLogin {
    http: reqwest::Client,
    client_id: String,
}

impl DeviceLogin {
    pub fn new(http: reqwest::Client, env: &ProfileEnv) -> Self {
        Self {
            http,
            client_id: login_client_id(env),
        }
    }

    /// Step 1: ask Twitch for a code. Returns it plus the page to open.
    pub async fn request_code(&self) -> TwitchResult<(DeviceCode, String)> {
        let res = self
            .http
            .post(DEVICE_URL)
            .header("Client-Id", &self.client_id)
            .form(&[("client_id", self.client_id.as_str()), ("scopes", "")])
            .send()
            .await?;
        if !res.status().is_success() {
            return Err(TwitchError::Other(format!(
                "Device code request failed: {}",
                res.status().as_u16()
            )));
        }
        let code: DeviceCode = res.json().await?;
        let url = activation_url(
            code.verification_uri.as_deref(),
            Some(&code.user_code),
            ACTIVATE_URL,
        );
        Ok((code, url))
    }

    /// Step 2: poll until the user confirms in the window. `cancelled` is checked
    /// before every poll (the user closed the window).
    pub async fn poll_token(
        &self,
        code: &DeviceCode,
        cancelled: impl Fn() -> bool,
    ) -> TwitchResult<TokenGrant> {
        let deadline = now_ms() + code.expires_in * 1000;
        let mut interval = Duration::from_millis((code.interval * 1000).max(1500) as u64);
        while now_ms() < deadline {
            if cancelled() {
                return Err(TwitchError::service(
                    codes::AUTH_LOGIN_CANCELLED,
                    "Login cancelled (window closed)",
                ));
            }
            tokio::time::sleep(interval).await;
            let sent = self
                .http
                .post(TOKEN_URL)
                .header("Client-Id", &self.client_id)
                .form(&[
                    ("client_id", self.client_id.as_str()),
                    ("device_code", code.device_code.as_str()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
                .send()
                .await;
            // A network blip must not end the login: poll again until the deadline.
            let Ok(res) = sent else { continue };
            let status = res.status().as_u16();
            let body = res.text().await.unwrap_or_default();
            let step = classify_token_response(status, &body);
            interval = next_poll_interval(interval, &step);
            match step {
                PollStep::Done(grant) => return Ok(grant),
                PollStep::Pending | PollStep::SlowDown => {}
                PollStep::Failed(err) => return Err(err),
            }
        }
        Err(TwitchError::service(
            codes::AUTH_LOGIN_TIMED_OUT,
            "Login timed out",
        ))
    }

    /// Step 3: store the new session (with the client id the token belongs to).
    pub async fn save_session(
        &self,
        sessions: &SessionStore,
        grant: &TokenGrant,
        window_cookies: &[(String, String)],
    ) -> TwitchResult<SessionData> {
        let (device_id, session_id) = sessions.ensure_ids();
        let login = match self
            .http
            .get(VALIDATE_URL)
            .header("Authorization", format!("OAuth {}", grant.access_token))
            .send()
            .await
        {
            Ok(res) => res
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| str_at(&v, &["login"]).map(str::to_string)),
            Err(_) => None,
        };
        let session = SessionData {
            access_token: grant.access_token.clone(),
            refresh_token: grant.refresh_token.clone(),
            expires_at: now_ms() + grant.expires_in * 1000,
            scopes: grant.scopes.clone(),
            device_id: Some(device_id),
            session_id: Some(session_id),
            cookies: Some(login_cookie_header(
                window_cookies,
                &grant.access_token,
                login.as_deref(),
            )),
            login_name: login,
            client_id: Some(self.client_id.clone()),
            extra: Default::default(),
        };
        sessions
            .save(&session)
            .map_err(|e| TwitchError::Other(e.to_string()))?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_down_adds_five_seconds_for_all_later_polls() {
        let start = Duration::from_secs(5);
        let slower = next_poll_interval(start, &PollStep::SlowDown);
        assert_eq!(slower, Duration::from_secs(10));
        // It stays: a pending answer afterwards does not bring the old interval back.
        assert_eq!(next_poll_interval(slower, &PollStep::Pending), slower);
        assert_eq!(
            next_poll_interval(slower, &PollStep::SlowDown),
            Duration::from_secs(15)
        );
        assert_eq!(next_poll_interval(start, &PollStep::Pending), start);
    }

    #[test]
    fn token_responses() {
        let done = classify_token_response(
            200,
            r#"{"access_token":"a","refresh_token":"r","expires_in":100,"scope":["x"]}"#,
        );
        assert_eq!(
            done,
            PollStep::Done(TokenGrant {
                access_token: "a".into(),
                refresh_token: Some("r".into()),
                expires_in: 100,
                scopes: vec!["x".into()]
            })
        );
        assert!(
            matches!(classify_token_response(200, r#"{"access_token":"a"}"#), PollStep::Done(g) if g.expires_in == 14_400)
        );
        assert_eq!(
            classify_token_response(400, r#"{"message":"authorization_pending"}"#),
            PollStep::Pending
        );
        assert_eq!(
            classify_token_response(400, r#"{"error":"slow_down"}"#),
            PollStep::SlowDown
        );
        let failed = |status, body| match classify_token_response(status, body) {
            PollStep::Failed(err) => (err.code(), err.to_string()),
            other => panic!("expected a failure, got {other:?}"),
        };
        let (code, _) = failed(400, r#"{"error":"expired_token"}"#);
        assert_eq!(code, Some(codes::AUTH_LOGIN_TIMED_OUT));
        let (code, _) = failed(400, r#"{"error":"access_denied"}"#);
        assert_eq!(code, Some(codes::AUTH_LOGIN_CANCELLED));
        let (code, message) = failed(400, r#"{"error":"invalid client"}"#);
        assert_eq!(code, Some(codes::AUTH_LOGIN_FAILED));
        assert!(message.contains("invalid client"));
        let (code, message) = failed(500, "oops");
        assert_eq!(code, Some(codes::AUTH_LOGIN_FAILED));
        assert!(message.contains("500"));
        let (code, _) = failed(200, "{}");
        assert_eq!(code, Some(codes::AUTH_LOGIN_FAILED));
    }

    #[test]
    fn login_cookies_dedupe_and_append_token() {
        let cookies = vec![
            ("unique_id".to_string(), "u".to_string()),
            ("persistent".to_string(), "p".to_string()),
            ("unique_id".to_string(), "u2".to_string()),
        ];
        assert_eq!(
            login_cookie_header(&cookies, "tok", Some("me")),
            "unique_id=u2; persistent=p; auth-token=tok; login=me"
        );
        assert_eq!(login_cookie_header(&[], "tok", None), "auth-token=tok");
    }
}
