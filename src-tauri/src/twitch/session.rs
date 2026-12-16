//! Port of `core/session.ts` + the `SessionData` shape from `core/storage.ts`.
//! `session.json` keeps the exact field names of the Electron app, so the
//! imported file (phase 1) is read as-is. Unknown fields are kept on write.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage::{JsonStore, SESSION_FILE};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionData {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Epoch milliseconds.
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Serialized cookie header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookies: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_name: Option<String>,
    /// Client the token was issued to. Missing on Android-era sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Fields to change on the stored session (`Partial<SessionData>`).
#[derive(Debug, Clone, Default)]
pub struct SessionPatch {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
    pub scopes: Option<Vec<String>>,
    pub device_id: Option<String>,
    pub session_id: Option<String>,
    pub cookies: Option<String>,
    pub login_name: Option<String>,
}

impl SessionPatch {
    fn apply(self, s: &mut SessionData) {
        if let Some(v) = self.access_token {
            s.access_token = v;
        }
        if self.refresh_token.is_some() {
            s.refresh_token = self.refresh_token;
        }
        if let Some(v) = self.expires_at {
            s.expires_at = v;
        }
        if let Some(v) = self.scopes {
            s.scopes = v;
        }
        if self.device_id.is_some() {
            s.device_id = self.device_id;
        }
        if self.session_id.is_some() {
            s.session_id = self.session_id;
        }
        if self.cookies.is_some() {
            s.cookies = self.cookies;
        }
        if self.login_name.is_some() {
            s.login_name = self.login_name;
        }
    }
}

fn parse(value: Option<Value>) -> Option<SessionData> {
    let s: SessionData = serde_json::from_value(value?).ok()?;
    (!s.access_token.trim().is_empty()).then_some(s)
}

fn hex_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[derive(Clone)]
pub struct SessionStore {
    store: Arc<JsonStore>,
}

impl SessionStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            store: Arc::new(JsonStore::new(dir, SESSION_FILE, None)),
        }
    }

    pub fn load(&self) -> Option<SessionData> {
        parse(self.store.load())
    }

    pub fn save(&self, session: &SessionData) -> std::io::Result<()> {
        let value = serde_json::to_value(session).map_err(std::io::Error::other)?;
        self.store.save(&value)
    }

    pub fn clear(&self) -> std::io::Result<()> {
        self.store.clear()
    }

    /// `updateSession`: merge into the stored session. Without a stored session a new
    /// one is only created when the patch carries a non-empty access token, so a
    /// late update can't resurrect a cleared session.
    pub fn update(&self, patch: SessionPatch) -> std::io::Result<()> {
        self.store.mutate(|existing| {
            let mut session = match parse(existing) {
                Some(s) => s,
                None => {
                    let token = patch
                        .access_token
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if token.is_empty() {
                        return None;
                    }
                    SessionData {
                        access_token: token,
                        expires_at: crate::twitch::js::now_ms(),
                        ..Default::default()
                    }
                }
            };
            patch.apply(&mut session);
            serde_json::to_value(session).ok()
        })?;
        Ok(())
    }

    /// `ensureSessionIds`: the stored device/session ids, generating any that are missing.
    pub fn ensure_ids(&self) -> (String, String) {
        let existing = self.load();
        let device_id = existing
            .as_ref()
            .and_then(|s| s.device_id.clone())
            .unwrap_or_else(hex_id);
        let session_id = existing
            .as_ref()
            .and_then(|s| s.session_id.clone())
            .unwrap_or_else(hex_id);
        let Some(existing) = existing else {
            // Don't create a session file just for ids.
            return (device_id, session_id);
        };
        if existing.device_id.is_none() || existing.session_id.is_none() {
            let _ = self.store.mutate(|current| {
                let mut s = parse(current)?;
                s.device_id.get_or_insert_with(|| device_id.clone());
                s.session_id.get_or_insert_with(|| session_id.clone());
                serde_json::to_value(s).ok()
            });
        }
        (device_id, session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_electron_session_and_keeps_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SESSION_FILE),
            r#"{"accessToken":"tok","expiresAt":5,"scopes":[],"cookies":"a=b","futureField":1}"#,
        )
        .unwrap();
        let store = SessionStore::new(dir.path());
        let s = store.load().unwrap();
        assert_eq!(s.access_token, "tok");
        assert_eq!(s.cookies.as_deref(), Some("a=b"));
        assert_eq!(s.client_id, None);
        store
            .update(SessionPatch {
                login_name: Some("me".into()),
                ..Default::default()
            })
            .unwrap();
        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join(SESSION_FILE)).unwrap())
                .unwrap();
        assert_eq!(raw["futureField"], json!(1));
        assert_eq!(raw["loginName"], json!("me"));
    }

    #[test]
    fn update_does_not_resurrect_a_cleared_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        store
            .update(SessionPatch {
                cookies: Some("x=y".into()),
                ..Default::default()
            })
            .unwrap();
        assert!(store.load().is_none());
        store
            .update(SessionPatch {
                access_token: Some("t".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.load().unwrap().access_token, "t");
    }

    #[test]
    fn ensure_ids_fills_missing_ids_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let (d0, _) = store.ensure_ids();
        assert_eq!(d0.len(), 32);
        assert!(store.load().is_none(), "no file without a session");
        store
            .save(&SessionData {
                access_token: "t".into(),
                ..Default::default()
            })
            .unwrap();
        let (d1, s1) = store.ensure_ids();
        let (d2, s2) = store.ensure_ids();
        assert_eq!((d1, s1), (d2, s2));
    }
}
