//! Low-level Twitch HTTP (GQL, Helix, validate/refresh, integrity, web cookies).
//!
//! Differences from the Electron client, on purpose:
//! - The client id and user agent come from the stored session (TV client for
//!   new logins, Android for old sessions), as on the login-fix branch.
//! - Request logging leaves out tokens and cookies, as before.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use super::errors::{parse_retry_after_ms, TwitchError, TwitchResult};
use super::js::{arr, at, now_ms, str_at};
use super::profile::{profile_for_session, ClientProfile, ProfileEnv};
use super::session::{SessionData, SessionPatch, SessionStore};

pub const GQL_URL: &str = "https://gql.twitch.tv/gql";
pub const INTEGRITY_URL: &str = "https://gql.twitch.tv/integrity";
pub const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
pub const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";

const COOKIE_ALLOWLIST: &[&str] = &[
    "device_id",
    "server_session_id",
    "unique_id",
    "unique_id_durable",
    "auth-token",
    "persistent",
    "twitch.lohp.countryCode",
];

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwitchUser {
    pub id: String,
    pub login: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidateInfo {
    pub login: String,
    pub user_id: String,
    pub expires_in: i64,
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RevalidateResult {
    Valid {
        expires_at: i64,
        expires_in: i64,
        login: Option<String>,
    },
    Refreshed {
        expires_at: i64,
        expires_in: i64,
        login: Option<String>,
    },
    MissingToken,
    Unauthorized,
    RefreshFailed {
        message: Option<String>,
    },
    Error {
        message: Option<String>,
    },
}

impl RevalidateResult {
    pub fn ok(&self) -> bool {
        matches!(self, Self::Valid { .. } | Self::Refreshed { .. })
    }

    /// The session is gone for good and the user has to sign in again. `Error`
    /// (the validate request itself failed) is not: the session is kept.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::MissingToken | Self::Unauthorized | Self::RefreshFailed { .. }
        )
    }
    /// Twitch no longer accepts a session that was there. `MissingToken` is not
    /// this: the user signed out, and a late answer arrived after it.
    pub fn is_expired(&self) -> bool {
        matches!(self, Self::Unauthorized | Self::RefreshFailed { .. })
    }
}

#[derive(Default)]
struct State {
    device_id: String,
    session_id: String,
    validate: Option<ValidateInfo>,
    integrity_token: Option<String>,
    client_version: String,
    cookie_header: String,
}

pub struct TwitchClient {
    http: reqwest::Client,
    sessions: SessionStore,
    env: ProfileEnv,
    /// `TWITCH_COOKIES` override.
    cookie_override: Option<String>,
    /// `TWITCH_CLIENT_SECRET`: only a confidential client has one. The device
    /// login is a public client and refreshes without it.
    client_secret: Option<String>,
    /// One session check at a time: a refresh token works once, so a second
    /// check must see the session the first one stored.
    revalidating: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

/// The form of the refresh_token grant. Without a secret (public client) the
/// field is left out, as Twitch documents it.
fn refresh_form<'a>(
    client_id: &'a str,
    client_secret: Option<&'a str>,
    refresh_token: &'a str,
) -> Vec<(&'static str, &'a str)> {
    let mut form = vec![("client_id", client_id)];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }
    form.push(("grant_type", "refresh_token"));
    form.push(("refresh_token", refresh_token));
    form
}

/// What a refused refresh means. A client error is Twitch turning the refresh
/// token down: the session is dead. 429 and server errors are Twitch having a
/// bad moment: the session is kept and the next check tries again.
fn refresh_failure(status: u16, body: Option<String>) -> RevalidateResult {
    let message = Some(body.unwrap_or_else(|| format!("Refresh failed ({status})")));
    if (400..500).contains(&status) && status != 429 {
        RevalidateResult::RefreshFailed { message }
    } else {
        RevalidateResult::Error { message }
    }
}

/// Turns the cookie strings we have into the header Twitch GQL expects:
/// only allowlisted keys, last value wins, `device_id` and `auth-token` set.
/// Returns `(header, device_id, server_session_id)`.
pub fn build_cookie_header(
    parts: &[String],
    fallback_device_id: &str,
    access_token: &str,
) -> (String, String, Option<String>) {
    let mut map: Vec<(String, String)> = Vec::new();
    let set = |map: &mut Vec<(String, String)>, k: &str, v: String| {
        if let Some(slot) = map.iter_mut().find(|(key, _)| key == k) {
            slot.1 = v;
        } else {
            map.push((k.to_string(), v));
        }
    };
    for part in parts {
        let mut kv = part.splitn(2, '=');
        let key = kv.next().unwrap_or("").trim();
        if key.is_empty() || !COOKIE_ALLOWLIST.contains(&key) {
            continue;
        }
        // `split("=", 2)` in JS drops everything after a second "=".
        let value = kv
            .next()
            .map(|v| v.split('=').next().unwrap_or(""))
            .unwrap_or("")
            .trim();
        set(&mut map, key, value.to_string());
    }
    let get = |map: &Vec<(String, String)>, k: &str| {
        map.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone())
    };
    let device_id = get(&map, "device_id")
        .or_else(|| get(&map, "unique_id"))
        .unwrap_or_else(|| fallback_device_id.to_string());
    set(&mut map, "device_id", device_id.clone());
    let server_session = get(&map, "server_session_id").filter(|s| !s.is_empty());
    set(&mut map, "auth-token", access_token.to_string());
    let header = map
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    (header, device_id, server_session)
}

pub fn split_cookie_string(s: &str) -> Vec<String> {
    s.split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

const MAX_ERROR_PAYLOAD: usize = 200;

/// The errors of one GQL answer (one entry of a batch), with the start of the entry.
fn entry_error(entry: &Value) -> Option<String> {
    let errors = arr(entry, &["errors"]);
    if errors.is_empty() {
        return None;
    }
    let messages = errors
        .iter()
        .map(|e| {
            str_at(e, &["message"])
                .map(str::to_string)
                .unwrap_or_else(|| e.to_string())
        })
        .collect::<Vec<_>>()
        .join("; ");
    // The start is enough to see what went wrong; whole answers reach megabytes.
    let payload: String = entry.to_string().chars().take(MAX_ERROR_PAYLOAD).collect();
    Some(format!("GQL errors: {messages} | payload={payload}"))
}

/// GQL answers HTTP 200 with `errors` inside; the TS client turned those into errors.
pub fn gql_payload_error(payload: &Value) -> Option<String> {
    match payload {
        Value::Array(items) => items.iter().find_map(entry_error),
        other => entry_error(other),
    }
}

/// A batch answer without the entries that failed.
#[derive(Debug, PartialEq)]
pub struct BatchAnswer {
    /// Entries without `errors`, in the order they came.
    pub entries: Vec<Value>,
    /// One message per entry that was left out.
    pub skipped: Vec<String>,
}

/// Twitch answers each query of a batch on its own, so one bad entry (a removed campaign,
/// a timeout for one id) must not throw the others away. Only a batch in which every
/// entry failed is an error. An answer that is not an array is checked as a single query.
pub fn split_batch_answer(payload: Value) -> Result<BatchAnswer, String> {
    let items = match payload {
        Value::Array(items) => items,
        other => {
            if let Some(message) = entry_error(&other) {
                return Err(message);
            }
            vec![other]
        }
    };
    let mut entries = Vec::with_capacity(items.len());
    let mut skipped = Vec::new();
    for entry in items {
        match entry_error(&entry) {
            Some(message) => skipped.push(message),
            None => entries.push(entry),
        }
    }
    if entries.is_empty() && !skipped.is_empty() {
        return Err(format!(
            "every entry of the batch failed ({}): {}",
            skipped.len(),
            skipped[0]
        ));
    }
    Ok(BatchAnswer { entries, skipped })
}

fn ids_need_refresh(device_id: &str, session_id: &str) -> bool {
    // UUID defaults (with dashes) are placeholders until the stored ids are loaded.
    device_id.is_empty()
        || session_id.is_empty()
        || device_id.contains('-')
        || session_id.contains('-')
}

impl TwitchClient {
    pub fn new(sessions: SessionStore, env: ProfileEnv) -> Self {
        let non_empty = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client");
        Self {
            http,
            sessions,
            env,
            cookie_override: non_empty("TWITCH_COOKIES"),
            client_secret: non_empty("TWITCH_CLIENT_SECRET"),
            revalidating: tokio::sync::Mutex::new(()),
            state: Mutex::new(State {
                device_id: uuid::Uuid::new_v4().to_string(),
                session_id: uuid::Uuid::new_v4().to_string(),
                client_version: "1.0.0".into(),
                ..Default::default()
            }),
        }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn session(&self) -> TwitchResult<SessionData> {
        self.sessions.load().ok_or_else(TwitchError::not_logged_in)
    }

    /// User agent for unauthenticated stream fetches (playlists, segments).
    pub fn stream_user_agent(&self) -> String {
        self.env.android_user_agent.clone()
    }

    /// Forget everything tied to the signed-in account. Call on login/logout so a
    /// different account never gets the previous one's identity or cookies.
    pub fn reset_user_state(&self) {
        let mut st = self.state();
        st.validate = None;
        st.cookie_header.clear();
        st.integrity_token = None;
    }

    fn ensure_ids(&self) {
        {
            let st = self.state();
            if !ids_need_refresh(&st.device_id, &st.session_id) {
                return;
            }
        }
        let (device_id, session_id) = self.sessions.ensure_ids();
        let mut st = self.state();
        st.device_id = device_id;
        st.session_id = session_id;
    }

    fn helix_headers(&self, session: &SessionData) -> reqwest::header::HeaderMap {
        let profile = profile_for_session(session.client_id.as_deref(), &self.env);
        let st = self.state();
        header_map(&[
            ("Accept", "*/*"),
            ("Accept-Language", "en-US"),
            ("Cache-Control", "no-cache"),
            ("Pragma", "no-cache"),
            ("User-Agent", &profile.user_agent),
            ("Authorization", &format!("Bearer {}", session.access_token)),
            ("Client-Id", &profile.client_id),
            ("Client-Session-Id", &st.session_id),
            ("X-Device-Id", &st.device_id),
        ])
    }

    async fn gql_headers(&self) -> TwitchResult<reqwest::header::HeaderMap> {
        let session = self.session()?;
        let profile = profile_for_session(session.client_id.as_deref(), &self.env);
        if profile.requires_integrity {
            self.ensure_integrity(&session, &profile).await?;
        }
        self.ensure_web_cookies().await?;
        let session = self.session()?;
        let st = self.state();
        let mut cookies = vec![format!("device_id={}", st.device_id)];
        if !st.cookie_header.is_empty() {
            cookies.push(st.cookie_header.clone());
        }
        let auth = format!("OAuth {}", session.access_token);
        let cookie = cookies.join("; ");
        let mut pairs: Vec<(&str, &str)> = vec![
            ("Accept", "*/*"),
            ("Accept-Language", "en-US"),
            ("Cache-Control", "no-cache"),
            ("Pragma", "no-cache"),
            ("User-Agent", &profile.user_agent),
            ("Authorization", &auth),
            ("Client-Id", &profile.client_id),
            ("Client-Session-Id", &st.session_id),
            ("X-Device-Id", &st.device_id),
            ("Cookie", &cookie),
            ("Origin", "https://www.twitch.tv"),
            ("Referer", "https://www.twitch.tv"),
        ];
        if profile.requires_integrity {
            if let Some(token) = st.integrity_token.as_deref() {
                pairs.push(("Client-Integrity", token));
            }
            pairs.push(("Client-Version", &st.client_version));
        }
        Ok(header_map(&pairs))
    }

    /// POST to GQL. A body that is an array is a batch and the answer is an array.
    /// Any `errors` in the answer, in any entry of a batch, fail the call.
    pub async fn gql(&self, body: &Value) -> TwitchResult<Value> {
        let payload = self.post_gql(body).await?;
        if let Some(message) = gql_payload_error(&payload) {
            return Err(TwitchError::Other(message));
        }
        Ok(payload)
    }

    /// POST a batch to GQL and keep the entries that worked; see `split_batch_answer`.
    pub async fn gql_batch(&self, body: &Value) -> TwitchResult<BatchAnswer> {
        let payload = self.post_gql(body).await?;
        split_batch_answer(payload).map_err(TwitchError::Other)
    }

    /// The HTTP part of a GQL call: fails on transport, 401 and other HTTP errors only.
    async fn post_gql(&self, body: &Value) -> TwitchResult<Value> {
        let headers = self.gql_headers().await?;
        let res = self
            .http
            .post(GQL_URL)
            .headers(headers)
            .json(body)
            .send()
            .await?;
        let status = res.status();
        if status.as_u16() == 401 {
            return Err(TwitchError::unauthorized());
        }
        if !status.is_success() {
            let retry_after = res.headers().get("retry-after").cloned();
            let text: String = res
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(MAX_ERROR_PAYLOAD)
                .collect();
            let message = format!("Twitch GQL error {}: {text}", status.as_u16());
            return Err(if status.as_u16() == 429 {
                TwitchError::RateLimited {
                    message,
                    retry_after_ms: parse_retry_after_ms(
                        retry_after.as_ref().and_then(|v| v.to_str().ok()),
                    ),
                }
            } else {
                TwitchError::Other(message)
            });
        }
        Ok(res.json().await?)
    }

    async fn ensure_integrity(
        &self,
        session: &SessionData,
        profile: &ClientProfile,
    ) -> TwitchResult<()> {
        if self.state().integrity_token.is_some() {
            return Ok(());
        }
        self.ensure_ids();
        let (device_id, session_id) = {
            let st = self.state();
            (st.device_id.clone(), st.session_id.clone())
        };
        let res = self
            .http
            .post(INTEGRITY_URL)
            .headers(header_map(&[
                ("Client-Id", &profile.client_id),
                ("X-Device-Id", &device_id),
                ("Client-Session-Id", &session_id),
                ("User-Agent", &profile.user_agent),
                ("Authorization", &format!("OAuth {}", session.access_token)),
                ("Origin", "https://www.twitch.tv"),
                ("Referer", "https://www.twitch.tv"),
                ("Accept", "*/*"),
                ("Accept-Language", "en-US"),
                ("Content-Type", "text/plain;charset=UTF-8"),
            ]))
            .body("")
            .send()
            .await?;
        let status = res.status();
        let client_version = res
            .headers()
            .get("client-version")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if !status.is_success() {
            let text = res.text().await.unwrap_or_default();
            return Err(TwitchError::Other(format!(
                "Integrity fetch failed {}: {text}",
                status.as_u16()
            )));
        }
        let data: Value = res.json().await.unwrap_or(Value::Null);
        let token = str_at(&data, &["token"]).unwrap_or("").to_string();
        if token.is_empty() {
            return Err(TwitchError::Other(
                "Integrity token missing in response".into(),
            ));
        }
        let mut st = self.state();
        st.integrity_token = Some(token);
        if let Some(v) = client_version {
            st.client_version = v;
        }
        Ok(())
    }

    async fn ensure_web_cookies(&self) -> TwitchResult<()> {
        self.ensure_ids();
        let session = self.session()?;

        let mut parts = {
            let st = self.state();
            let base = session
                .cookies
                .clone()
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| st.cookie_header.clone());
            split_cookie_string(&base)
        };
        if let Some(over) = &self.cookie_override {
            parts = over.split(';').map(|c| c.trim().to_string()).collect();
        }
        if parts.is_empty() {
            let profile = profile_for_session(session.client_id.as_deref(), &self.env);
            let res = self
                .http
                .get("https://www.twitch.tv/?no-cache=1")
                .headers(header_map(&[
                    ("User-Agent", &profile.user_agent),
                    ("Authorization", &format!("OAuth {}", session.access_token)),
                    ("Client-Id", &profile.client_id),
                    ("Accept", "*/*"),
                    ("Accept-Language", "en-US"),
                    ("Cache-Control", "no-cache"),
                    ("Pragma", "no-cache"),
                ]))
                .send()
                .await?;
            parts = res
                .headers()
                .get_all(reqwest::header::SET_COOKIE)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .map(|c| c.split(';').next().unwrap_or("").trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
        }

        let validate = self.validate_info().await?;
        let fallback_device = self.state().device_id.clone();
        let (header, device_id, server_session) =
            build_cookie_header(&parts, &fallback_device, &session.access_token);
        let session_id = {
            let mut st = self.state();
            st.device_id = device_id.clone();
            if let Some(sid) = server_session {
                st.session_id = sid;
            }
            st.cookie_header = header.clone();
            st.session_id.clone()
        };
        let _ = self.sessions.update(SessionPatch {
            cookies: Some(header),
            device_id: Some(device_id),
            session_id: Some(session_id),
            login_name: Some(validate.login),
            ..Default::default()
        });
        Ok(())
    }

    async fn request_validate(&self, token: &str) -> Result<Value, (u16, Option<String>)> {
        let res = self
            .http
            .get(VALIDATE_URL)
            .header("Authorization", format!("OAuth {token}"))
            .send()
            .await
            .map_err(|e| (0, Some(e.to_string())))?;
        let status = res.status().as_u16();
        if status == 401 {
            return Err((401, None));
        }
        if !res.status().is_success() {
            let text = res.text().await.ok().filter(|t| !t.is_empty());
            return Err((status, text));
        }
        res.json::<Value>()
            .await
            .map_err(|e| (0, Some(e.to_string())))
    }

    fn validate_from(data: &Value) -> ValidateInfo {
        ValidateInfo {
            login: str_at(data, &["login"]).unwrap_or("").to_string(),
            user_id: str_at(data, &["user_id"]).unwrap_or("").to_string(),
            expires_in: data
                .get("expires_in")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0) as i64,
            scopes: string_list(data.get("scopes")),
        }
    }

    pub async fn validate_info(&self) -> TwitchResult<ValidateInfo> {
        if let Some(v) = self.state().validate.clone() {
            return Ok(v);
        }
        let session = self.session()?;
        match self.request_validate(&session.access_token).await {
            Ok(data) => {
                let info = Self::validate_from(&data);
                self.state().validate = Some(info.clone());
                Ok(info)
            }
            Err((401, _)) => Err(TwitchError::unauthorized()),
            Err((status, message)) => {
                let mut text = "Validate failed".to_string();
                if status != 0 {
                    text.push_str(&format!(": {status}"));
                }
                if let Some(m) = message {
                    text.push(' ');
                    text.push_str(&m);
                }
                Err(TwitchError::Other(text))
            }
        }
    }

    async fn refresh_access_token(
        &self,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<(String, Option<String>, i64, Vec<String>), RevalidateResult> {
        let res = self
            .http
            .post(TOKEN_URL)
            .header("Client-Id", client_id)
            .form(&refresh_form(
                client_id,
                self.client_secret.as_deref(),
                refresh_token,
            ))
            .send()
            .await
            .map_err(|e| RevalidateResult::Error {
                message: Some(e.to_string()),
            })?;
        let status = res.status();
        if !status.is_success() {
            let text = res.text().await.ok().filter(|t| !t.is_empty());
            return Err(refresh_failure(status.as_u16(), text));
        }
        let data: Value = res.json().await.map_err(|e| RevalidateResult::Error {
            message: Some(e.to_string()),
        })?;
        let Some(access) = str_at(&data, &["access_token"]).filter(|s| !s.is_empty()) else {
            return Err(RevalidateResult::RefreshFailed {
                message: Some("Missing access token".into()),
            });
        };
        let expires_in = data
            .get("expires_in")
            .and_then(Value::as_f64)
            .filter(|f| f.is_finite())
            .map(|f| f as i64)
            .unwrap_or(4 * 60 * 60);
        Ok((
            access.to_string(),
            str_at(&data, &["refresh_token"]).map(str::to_string),
            expires_in,
            string_list(data.get("scope")).unwrap_or_default(),
        ))
    }

    /// Checks the stored token with Twitch and, when Twitch rejects it, trades
    /// the refresh token for a new one.
    pub async fn revalidate_session(&self) -> RevalidateResult {
        let _one_at_a_time = self.revalidating.lock().await;
        let session = self.sessions.load();
        let token = session
            .as_ref()
            .map(|s| s.access_token.trim().to_string())
            .unwrap_or_default();
        if token.is_empty() {
            return RevalidateResult::MissingToken;
        }
        let session = session.expect("checked above");
        match self.request_validate(&token).await {
            Ok(data) => {
                let info = Self::validate_from(&data);
                let expires_at = now_ms() + info.expires_in * 1000;
                let scopes = info
                    .scopes
                    .clone()
                    .unwrap_or_else(|| session.scopes.clone());
                self.state().validate = Some(info.clone());
                let _ = self.sessions.update(SessionPatch {
                    expires_at: Some(expires_at),
                    login_name: Some(info.login.clone()),
                    scopes: Some(scopes),
                    ..Default::default()
                });
                RevalidateResult::Valid {
                    expires_at,
                    expires_in: info.expires_in,
                    login: Some(info.login),
                }
            }
            Err((401, _)) => {
                let Some(refresh) = session
                    .refresh_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return RevalidateResult::Unauthorized;
                };
                let client_id =
                    profile_for_session(session.client_id.as_deref(), &self.env).client_id;
                match self.refresh_access_token(&client_id, refresh).await {
                    Err(result) => result,
                    Ok((access, new_refresh, expires_in, scopes)) => {
                        let expires_in = expires_in.max(0);
                        let expires_at = now_ms() + expires_in * 1000;
                        self.state().validate = None;
                        let _ = self.sessions.update(SessionPatch {
                            access_token: Some(access),
                            refresh_token: Some(new_refresh.unwrap_or_else(|| refresh.to_string())),
                            expires_at: Some(expires_at),
                            scopes: Some(if scopes.is_empty() {
                                session.scopes.clone()
                            } else {
                                scopes
                            }),
                            ..Default::default()
                        });
                        RevalidateResult::Refreshed {
                            expires_at,
                            expires_in,
                            login: session.login_name.clone(),
                        }
                    }
                }
            }
            Err((status, message)) => RevalidateResult::Error {
                message: message.or_else(|| {
                    Some(if status != 0 {
                        format!("Validate failed ({status})")
                    } else {
                        "Validate failed".into()
                    })
                }),
            },
        }
    }

    /// The signed-in user: Helix first, then GQL `currentUser`, then the validate data.
    pub async fn user(&self) -> TwitchResult<TwitchUser> {
        let validate = self.validate_info().await?;
        let session = self.session()?;
        let headers = self.helix_headers(&session);

        let helix = self
            .http
            .get(format!(
                "https://api.twitch.tv/helix/users?id={}",
                validate.user_id
            ))
            .headers(headers.clone())
            .send()
            .await;
        if let Ok(res) = helix {
            if res.status().as_u16() == 401 {
                return Err(TwitchError::unauthorized());
            }
            if res.status().is_success() {
                if let Ok(data) = res.json::<Value>().await {
                    if let Some(u) = arr(&data, &["data"]).first() {
                        return Ok(TwitchUser {
                            id: str_at(u, &["id"]).unwrap_or("").into(),
                            login: str_at(u, &["login"]).unwrap_or("").into(),
                            display_name: str_at(u, &["display_name"]).unwrap_or("").into(),
                            profile_image_url: str_at(u, &["profile_image_url"]).map(Into::into),
                            email: str_at(u, &["email"]).map(Into::into),
                        });
                    }
                }
            }
        }

        let body = json!({
            "query": "query CurrentUser { currentUser { id login displayName profileImageURL(width: 70) email } }",
            "variables": {},
        });
        let res = self
            .http
            .post(GQL_URL)
            .headers(headers)
            .json(&body)
            .send()
            .await?;
        if res.status().as_u16() == 401 {
            return Err(TwitchError::unauthorized());
        }
        if !res.status().is_success() {
            let code = res.status().as_u16();
            let text: String = res
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(MAX_ERROR_PAYLOAD)
                .collect();
            return Err(TwitchError::Other(format!(
                "Twitch GQL error {code}: {text}"
            )));
        }
        let payload: Value = res.json().await?;
        match at(&payload, &["data", "currentUser"]) {
            Some(u) => Ok(TwitchUser {
                id: str_at(u, &["id"]).unwrap_or("").into(),
                login: str_at(u, &["login"]).unwrap_or("").into(),
                display_name: str_at(u, &["displayName"]).unwrap_or("").into(),
                profile_image_url: str_at(u, &["profileImageURL"]).map(Into::into),
                email: str_at(u, &["email"]).map(Into::into),
            }),
            None => Ok(TwitchUser {
                id: validate.user_id.clone(),
                login: validate.login.clone(),
                display_name: validate.login,
                profile_image_url: None,
                email: None,
            }),
        }
    }
}

fn string_list(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array().map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
}

pub fn header_map(pairs: &[(&str, &str)]) -> reqwest::header::HeaderMap {
    use reqwest::header::{HeaderName, HeaderValue};
    let mut map = reqwest::header::HeaderMap::new();
    for (k, v) in pairs {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(name, value);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_dead_session_is_fatal() {
        use super::RevalidateResult as R;
        let valid = R::Valid {
            expires_at: 1,
            expires_in: 1,
            login: None,
        };
        assert!(!valid.is_fatal());
        assert!(!R::Error { message: None }.is_fatal());
        assert!(R::MissingToken.is_fatal());
        assert!(R::Unauthorized.is_fatal());
        assert!(R::RefreshFailed { message: None }.is_fatal());
        // Only a session Twitch turned down has expired; none at all is a sign-out.
        assert!(R::Unauthorized.is_expired());
        assert!(R::RefreshFailed { message: None }.is_expired());
        assert!(!R::MissingToken.is_expired());
        assert!(!valid.is_expired());
        assert!(!R::Error { message: None }.is_expired());
    }

    #[test]
    fn a_public_client_refreshes_without_a_secret() {
        assert_eq!(
            super::refresh_form("cid", None, "r1"),
            vec![
                ("client_id", "cid"),
                ("grant_type", "refresh_token"),
                ("refresh_token", "r1"),
            ]
        );
        assert_eq!(
            super::refresh_form("cid", Some("s3cret"), "r1"),
            vec![
                ("client_id", "cid"),
                ("client_secret", "s3cret"),
                ("grant_type", "refresh_token"),
                ("refresh_token", "r1"),
            ]
        );
    }

    #[test]
    fn only_a_refused_refresh_token_ends_the_session() {
        use super::{refresh_failure, RevalidateResult as R};
        // Twitch answers 400 "Invalid refresh token", or 401 once it is too old.
        let refused = refresh_failure(400, Some("Invalid refresh token".into()));
        assert_eq!(
            refused,
            R::RefreshFailed {
                message: Some("Invalid refresh token".into())
            }
        );
        assert!(refresh_failure(401, None).is_fatal());
        assert!(refresh_failure(403, None).is_fatal());
        // Rate limit or a Twitch outage: keep the session, try again later.
        for status in [429, 500, 503] {
            let kept = refresh_failure(status, None);
            assert!(!kept.is_fatal(), "{status}");
            assert_eq!(
                kept,
                R::Error {
                    message: Some(format!("Refresh failed ({status})"))
                }
            );
        }
    }

    use super::*;

    fn parts(s: &[&str]) -> Vec<String> {
        s.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn cookie_header_keeps_allowlist_and_sets_auth() {
        let (header, device, server) = build_cookie_header(
            &parts(&[
                "unique_id=u1",
                "twilight-user=secret",
                "server_session_id=s1",
                "persistent=p",
            ]),
            "fallback",
            "tok",
        );
        assert_eq!(
            header,
            "unique_id=u1; server_session_id=s1; persistent=p; device_id=u1; auth-token=tok"
        );
        assert_eq!(device, "u1");
        assert_eq!(server.as_deref(), Some("s1"));
    }

    #[test]
    fn cookie_header_last_value_wins_and_replaces_stale_token() {
        let (header, device, server) = build_cookie_header(
            &parts(&["device_id=a", "auth-token=old", "device_id=b"]),
            "fallback",
            "new",
        );
        assert_eq!(header, "device_id=b; auth-token=new");
        assert_eq!(device, "b");
        assert_eq!(server, None);
    }

    #[test]
    fn cookie_header_falls_back_to_generated_device_id() {
        let (header, device, _) = build_cookie_header(&[], "dev", "t");
        assert_eq!(header, "device_id=dev; auth-token=t");
        assert_eq!(device, "dev");
    }

    #[test]
    fn gql_errors_are_surfaced_from_batches() {
        assert_eq!(gql_payload_error(&json!({"data": {}})), None);
        let err = gql_payload_error(
            &json!([{"data": {}}, {"errors": [{"message": "PersistedQueryNotFound"}]}]),
        )
        .unwrap();
        assert!(err.starts_with("GQL errors: PersistedQueryNotFound | payload="));
    }

    #[test]
    fn a_failed_batch_entry_is_skipped() {
        let answer = split_batch_answer(json!([
            {"data": {"user": {"dropCampaign": {"id": "c1"}}}},
            {"errors": [{"message": "service error"}], "data": null}
        ]))
        .unwrap();
        assert_eq!(
            answer.entries,
            vec![json!({"data": {"user": {"dropCampaign": {"id": "c1"}}}})]
        );
        assert_eq!(answer.skipped.len(), 1);
        assert!(answer.skipped[0].starts_with("GQL errors: service error | payload="));
    }

    #[test]
    fn a_batch_where_every_entry_failed_is_an_error() {
        let err = split_batch_answer(json!([
            {"errors": [{"message": "service error"}]},
            {"errors": [{"message": "timeout"}]}
        ]))
        .unwrap_err();
        assert!(err.starts_with("every entry of the batch failed (2): GQL errors: service error"));
    }

    #[test]
    fn a_single_answer_with_errors_is_an_error() {
        assert!(split_batch_answer(json!({"errors": [{"message": "x"}]})).is_err());
        let ok = split_batch_answer(json!({"data": {}})).unwrap();
        assert_eq!(ok.entries, vec![json!({"data": {}})]);
        assert!(split_batch_answer(json!([])).unwrap().entries.is_empty());
    }

    #[test]
    fn placeholder_ids_need_refresh() {
        assert!(ids_need_refresh("a-b", "c"));
        assert!(ids_need_refresh("", "c"));
        assert!(!ids_need_refresh("abc", "def"));
    }
}
