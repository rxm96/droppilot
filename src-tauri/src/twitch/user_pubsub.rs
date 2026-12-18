//! Listens to the signed-in user's `user-drop-events.<id>` and `onsite-notifications.<id>` PubSub topics and
//! forwards drop progress, drop claims and drop reminder notifications.
//!
//! Same split as the tracker: [`PubSubCore`] is a synchronous state machine
//! (testable without network or timers), [`UserPubSub`] runs its actions.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};

use super::client::VALIDATE_URL;
use super::js::now_ms;
use super::pubsub_ws::{self, SocketEvent};
use super::session::SessionStore;
use super::tracker::{nonce, PUBSUB_URL};

const DROPS_TOPIC_PREFIX: &str = "user-drop-events.";
const NOTIFICATIONS_TOPIC_PREFIX: &str = "onsite-notifications.";
const DEFAULT_NOTIFICATION_TYPES: &[&str] = &[
    "user_drop_reward_reminder_notification",
    "quests_viewer_reward_campaign_earned_emote",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    DropProgress,
    DropClaim,
    Notification,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPubSubEvent {
    pub kind: EventKind,
    pub at: i64,
    pub topic: String,
    pub message_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_progress_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_progress_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_type: Option<String>,
}

impl UserPubSubEvent {
    fn new(kind: EventKind, at: i64, topic: String, message_type: String) -> Self {
        Self {
            kind,
            at,
            topic,
            message_type,
            drop_id: None,
            drop_instance_id: None,
            current_progress_min: None,
            required_progress_min: None,
            notification_type: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PubSubState {
    Idle,
    Ok,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnState {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPubSubStatus {
    pub state: PubSubState,
    pub connection_state: ConnState,
    pub listening: bool,
    pub reconnect_attempts: u32,
    pub last_message_at: Option<i64>,
    pub last_error_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_message: Option<String>,
    pub events: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_user_id: Option<String>,
}

fn string_value(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn finite_number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                t.parse::<f64>().ok().filter(|f| f.is_finite())
            }
        }
        _ => None,
    }
}

/// `parseUserPubSubEvent`. `message` is the inner PubSub message: a JSON string or
/// an already decoded object.
pub fn parse_event(
    topic: Option<&str>,
    message: Option<&Value>,
    at: i64,
    notification_types: &[String],
) -> Option<UserPubSubEvent> {
    let topic = topic.filter(|t| !t.is_empty())?;
    let payload: Value = match message? {
        Value::String(s) if !s.is_empty() => serde_json::from_str(s).ok()?,
        Value::Object(_) => message?.clone(),
        _ => return None,
    };
    let message_type = string_value(payload.get("type"))?;
    let data = payload.get("data").filter(|d| d.is_object());
    let field = |a: &str, b: &str| {
        data.and_then(|d| d.get(a).filter(|v| !v.is_null()).or_else(|| d.get(b)))
    };

    if topic.starts_with(DROPS_TOPIC_PREFIX) {
        let drop_id = string_value(field("drop_id", "dropId"));
        return match message_type.as_str() {
            "drop-progress" => {
                let mut e =
                    UserPubSubEvent::new(EventKind::DropProgress, at, topic.into(), message_type);
                e.drop_id = drop_id;
                e.current_progress_min =
                    finite_number(field("current_progress_min", "currentProgressMin"));
                e.required_progress_min =
                    finite_number(field("required_progress_min", "requiredProgressMin"));
                Some(e)
            }
            "drop-claim" => {
                let mut e =
                    UserPubSubEvent::new(EventKind::DropClaim, at, topic.into(), message_type);
                e.drop_id = drop_id;
                e.drop_instance_id = string_value(field("drop_instance_id", "dropInstanceId"));
                Some(e)
            }
            _ => None,
        };
    }
    if !topic.starts_with(NOTIFICATIONS_TOPIC_PREFIX) || message_type != "create-notification" {
        return None;
    }
    let notification = data
        .and_then(|d| d.get("notification"))
        .filter(|n| n.is_object());
    let notification_type = string_value(notification.and_then(|n| n.get("type")))?;
    if !notification_types.is_empty() && !notification_types.contains(&notification_type) {
        return None;
    }
    let mut e = UserPubSubEvent::new(EventKind::Notification, at, topic.into(), message_type);
    e.notification_type = Some(notification_type);
    Some(e)
}

#[derive(Debug, Clone)]
pub struct PubSubOptions {
    pub ws_url: String,
    pub reconnect_min_ms: i64,
    pub reconnect_max_ms: i64,
    pub ping_interval_ms: i64,
    pub auth_sync_interval_ms: i64,
    pub notification_types: Vec<String>,
}

impl Default for PubSubOptions {
    fn default() -> Self {
        Self {
            ws_url: PUBSUB_URL.into(),
            reconnect_min_ms: 1_500,
            reconnect_max_ms: 60_000,
            ping_interval_ms: 4 * 60_000,
            auth_sync_interval_ms: 20_000,
            notification_types: DEFAULT_NOTIFICATION_TYPES
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

impl PubSubOptions {
    fn clamped(mut self) -> Self {
        self.reconnect_min_ms = self.reconnect_min_ms.max(1_000);
        self.reconnect_max_ms = self.reconnect_max_ms.max(self.reconnect_min_ms);
        self.ping_interval_ms = self.ping_interval_ms.max(30_000);
        self.auth_sync_interval_ms = self.auth_sync_interval_ms.max(5_000);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Validate the stored token; answer with [`PubSubCore::on_auth`].
    ResolveAuth {
        generation: u64,
    },
    Connect {
        generation: u64,
    },
    Send {
        text: String,
    },
    Close,
    /// Base delay; the driver adds up to 500 ms of jitter.
    ReconnectAfter {
        delay_ms: i64,
    },
    Emit(UserPubSubEvent),
}

/// Result of validating the stored token.
#[derive(Debug, Clone, PartialEq)]
pub enum AuthResult {
    Ok {
        user_id: String,
        access_token: String,
    },
    /// No usable session (not logged in, or validate answered without a user id).
    Missing,
    Failed(String),
}

pub struct PubSubCore {
    opts: PubSubOptions,
    state: PubSubState,
    conn: ConnState,
    has_socket: bool,
    /// A PING went out and no PONG has come back yet.
    awaiting_pong: bool,
    resolving: bool,
    reconnect_attempts: u32,
    reconnect_pending: bool,
    last_message_at: Option<i64>,
    last_error_at: Option<i64>,
    last_error_message: Option<String>,
    events: u64,
    listening: bool,
    running: bool,
    disposed: bool,
    /// Bumped whenever the current socket/auth attempt is abandoned.
    generation: u64,
    current_user_id: Option<String>,
    current_access_token: Option<String>,
}

impl PubSubCore {
    pub fn new(opts: PubSubOptions) -> Self {
        Self {
            opts: opts.clamped(),
            state: PubSubState::Idle,
            conn: ConnState::Disconnected,
            has_socket: false,
            awaiting_pong: false,
            resolving: false,
            reconnect_attempts: 0,
            reconnect_pending: false,
            last_message_at: None,
            last_error_at: None,
            last_error_message: None,
            events: 0,
            listening: false,
            running: false,
            disposed: false,
            generation: 0,
            current_user_id: None,
            current_access_token: None,
        }
    }

    pub fn status(&self) -> UserPubSubStatus {
        UserPubSubStatus {
            state: self.state,
            connection_state: self.conn,
            listening: self.listening,
            reconnect_attempts: self.reconnect_attempts,
            last_message_at: self.last_message_at,
            last_error_at: self.last_error_at,
            last_error_message: self.last_error_message.clone(),
            events: self.events,
            current_user_id: self.current_user_id.clone(),
        }
    }

    pub fn start(&mut self, out: &mut Vec<Action>) {
        if self.disposed || self.running {
            return;
        }
        self.running = true;
        self.ensure_connection(out);
    }

    pub fn notify_session_changed(&mut self, out: &mut Vec<Action>) {
        if self.disposed {
            return;
        }
        self.current_access_token = None;
        self.current_user_id = None;
        self.disconnect(true, out);
        if self.running {
            self.ensure_connection(out);
        }
    }

    /// Periodic check of the stored session (`syncSessionState`).
    pub fn on_auth_sync(&mut self, stored_token: Option<&str>, out: &mut Vec<Action>) {
        if !self.running || self.disposed {
            return;
        }
        let token = stored_token.map(str::trim).unwrap_or("");
        if token.is_empty() {
            self.current_access_token = None;
            self.current_user_id = None;
            self.listening = false;
            self.state = PubSubState::Idle;
            self.last_error_message = None;
            self.disconnect(true, out);
            return;
        }
        if self
            .current_access_token
            .as_deref()
            .is_some_and(|t| t != token)
        {
            self.current_access_token = Some(token.to_string());
            self.listening = false;
            self.disconnect(true, out);
            self.ensure_connection(out);
            return;
        }
        if self.conn == ConnState::Disconnected && !self.reconnect_pending {
            self.ensure_connection(out);
        }
    }

    fn ensure_connection(&mut self, out: &mut Vec<Action>) {
        if !self.running || self.disposed || self.resolving {
            return;
        }
        if self.has_socket && self.conn != ConnState::Disconnected {
            return;
        }
        self.conn = ConnState::Connecting;
        self.resolving = true;
        self.generation += 1;
        out.push(Action::ResolveAuth {
            generation: self.generation,
        });
    }

    pub fn on_auth(
        &mut self,
        generation: u64,
        result: AuthResult,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        if generation != self.generation || !self.resolving {
            return;
        }
        self.resolving = false;
        if !self.running || self.disposed {
            self.conn = ConnState::Disconnected;
            return;
        }
        match result {
            AuthResult::Ok {
                user_id,
                access_token,
            } => {
                self.current_access_token = Some(access_token);
                self.current_user_id = Some(user_id);
                self.has_socket = true;
                out.push(Action::Connect {
                    generation: self.generation,
                });
            }
            other => {
                if let AuthResult::Failed(message) = other {
                    self.mark_error(message, now);
                }
                self.conn = ConnState::Disconnected;
                self.listening = false;
                if self.state != PubSubState::Error {
                    self.state = PubSubState::Idle;
                }
                self.schedule_reconnect(Some(self.opts.auth_sync_interval_ms), out);
            }
        }
    }

    fn disconnect(&mut self, clear_state: bool, out: &mut Vec<Action>) {
        let had_socket = self.has_socket;
        self.has_socket = false;
        self.awaiting_pong = false;
        self.resolving = false;
        self.generation += 1;
        self.conn = ConnState::Disconnected;
        self.listening = false;
        if clear_state {
            self.reconnect_attempts = 0;
        }
        if had_socket {
            out.push(Action::Close);
        }
    }

    fn schedule_reconnect(&mut self, delay_ms: Option<i64>, out: &mut Vec<Action>) {
        if !self.running || self.disposed || self.reconnect_pending {
            return;
        }
        self.reconnect_attempts += 1;
        let exp = (self.reconnect_attempts - 1).min(6);
        let base = delay_ms
            .unwrap_or_else(|| (self.opts.reconnect_min_ms << exp).min(self.opts.reconnect_max_ms));
        self.reconnect_pending = true;
        out.push(Action::ReconnectAfter { delay_ms: base });
    }

    pub fn on_reconnect_due(&mut self, out: &mut Vec<Action>) {
        if !self.reconnect_pending {
            return;
        }
        self.reconnect_pending = false;
        self.ensure_connection(out);
    }

    pub fn on_socket_open(&mut self, generation: u64, out: &mut Vec<Action>) {
        if generation != self.generation {
            return;
        }
        self.reconnect_pending = false;
        self.awaiting_pong = false;
        self.conn = ConnState::Connected;
        self.state = PubSubState::Ok;
        // Attempts reset only once Twitch accepts the LISTEN.
        self.last_error_message = None;
        let user = self.current_user_id.clone().unwrap_or_default();
        out.push(Action::Send {
            text: json!({
                "type": "LISTEN",
                "nonce": nonce(),
                "data": {
                    "topics": [format!("{DROPS_TOPIC_PREFIX}{user}"), format!("{NOTIFICATIONS_TOPIC_PREFIX}{user}")],
                    "auth_token": self.current_access_token.clone().unwrap_or_default(),
                },
            })
            .to_string(),
        });
    }

    pub fn on_socket_error(&mut self, generation: u64, message: &str, now: i64) {
        if generation == self.generation {
            self.mark_error(message.to_string(), now);
        }
    }

    pub fn on_socket_closed(&mut self, generation: u64, out: &mut Vec<Action>) {
        if generation != self.generation {
            return;
        }
        self.has_socket = false;
        self.listening = false;
        self.conn = ConnState::Disconnected;
        self.generation += 1;
        self.schedule_reconnect(None, out);
    }

    /// Send a PING. A socket that never answered the previous PING is
    /// half-open (sleep, Wi-Fi switch): reconnect it.
    pub fn ping(&mut self, out: &mut Vec<Action>) {
        if self.conn == ConnState::Connected && self.has_socket {
            if self.awaiting_pong {
                self.disconnect(false, out);
                self.schedule_reconnect(None, out);
                return;
            }
            self.awaiting_pong = true;
            out.push(Action::Send {
                text: r#"{"type":"PING"}"#.into(),
            });
        }
    }

    pub fn on_socket_text(&mut self, generation: u64, text: &str, now: i64, out: &mut Vec<Action>) {
        if generation != self.generation {
            return;
        }
        let Ok(envelope) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let kind = envelope
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_uppercase();
        match kind.as_str() {
            "PONG" => {
                self.awaiting_pong = false;
                self.state = PubSubState::Ok;
                self.last_error_message = None;
            }
            "RECONNECT" => {
                self.disconnect(true, out);
                self.schedule_reconnect(Some(500), out);
            }
            "RESPONSE" => {
                let error = envelope
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !error.is_empty() {
                    self.listening = false;
                    self.mark_error(format!("PubSub listen failed: {error}"), now);
                    self.disconnect(false, out);
                    // Exponential backoff: a persistent rejection must not loop every ~2s.
                    self.schedule_reconnect(None, out);
                } else {
                    self.reconnect_attempts = 0;
                    self.listening = true;
                    self.state = PubSubState::Ok;
                    self.last_error_message = None;
                }
            }
            "MESSAGE" => {
                let topic = envelope.pointer("/data/topic").and_then(Value::as_str);
                let message = envelope.pointer("/data/message");
                if let Some(event) = parse_event(topic, message, now, &self.opts.notification_types)
                {
                    self.record(event, out);
                }
            }
            _ => {}
        }
    }

    fn record(&mut self, event: UserPubSubEvent, out: &mut Vec<Action>) {
        self.state = PubSubState::Ok;
        self.last_error_message = None;
        self.last_message_at = Some(event.at);
        self.events += 1;
        out.push(Action::Emit(event));
    }

    /// Synthetic event for the debug view.
    pub fn debug_event(
        &mut self,
        kind: EventKind,
        drop_id: Option<String>,
        current: Option<f64>,
        required: Option<f64>,
        now: i64,
        out: &mut Vec<Action>,
    ) -> UserPubSubEvent {
        let user = self
            .current_user_id
            .clone()
            .unwrap_or_else(|| "debug".into());
        let mut e = match kind {
            EventKind::Notification => {
                let mut e = UserPubSubEvent::new(
                    kind,
                    now,
                    format!("{NOTIFICATIONS_TOPIC_PREFIX}{user}"),
                    "create-notification".into(),
                );
                e.notification_type = Some("user_drop_reward_reminder_notification".into());
                e
            }
            EventKind::DropClaim => {
                let mut e = UserPubSubEvent::new(
                    kind,
                    now,
                    format!("{DROPS_TOPIC_PREFIX}{user}"),
                    "drop-claim".into(),
                );
                e.drop_instance_id = Some(format!("debug-claim-{now}"));
                e
            }
            EventKind::DropProgress => {
                let mut e = UserPubSubEvent::new(
                    kind,
                    now,
                    format!("{DROPS_TOPIC_PREFIX}{user}"),
                    "drop-progress".into(),
                );
                e.current_progress_min = current;
                e.required_progress_min = required;
                e
            }
        };
        if kind != EventKind::Notification {
            e.drop_id = drop_id;
        }
        self.record(e.clone(), out);
        e
    }

    fn mark_error(&mut self, message: String, now: i64) {
        self.state = PubSubState::Error;
        self.last_error_at = Some(now);
        self.last_error_message = Some(message);
    }
}

// ---------------------------------------------------------------------------
// Driver

enum Input {
    Auth(u64, AuthResult),
    Socket(u64, SocketEvent),
    ReconnectDue,
    SessionChanged,
}

pub struct UserPubSub {
    core: Arc<Mutex<PubSubCore>>,
    sessions: SessionStore,
    http: reqwest::Client,
    inputs: mpsc::UnboundedSender<Input>,
    socket: Mutex<Option<mpsc::UnboundedSender<String>>>,
    events: broadcast::Sender<UserPubSubEvent>,
    ws_url: String,
}

impl UserPubSub {
    /// Creates and starts the listener. Must be called inside a tokio runtime.
    pub fn start(sessions: SessionStore, http: reqwest::Client, opts: PubSubOptions) -> Arc<Self> {
        let ping_ms = opts.ping_interval_ms.max(30_000) as u64;
        let sync_ms = opts.auth_sync_interval_ms.max(5_000) as u64;
        let ws_url = opts.ws_url.clone();
        let (tx, mut rx) = mpsc::unbounded_channel::<Input>();
        let (events, _) = broadcast::channel(64);
        let this = Arc::new(Self {
            core: Arc::new(Mutex::new(PubSubCore::new(opts))),
            sessions,
            http,
            inputs: tx,
            socket: Mutex::new(None),
            events,
            ws_url,
        });
        let weak = Arc::downgrade(&this);
        tokio::spawn(async move {
            let mut ping = tokio::time::interval(Duration::from_millis(ping_ms));
            let mut sync = tokio::time::interval(Duration::from_millis(sync_ms));
            ping.tick().await;
            sync.tick().await;
            loop {
                let input = tokio::select! {
                    input = rx.recv() => match input { Some(i) => Some(i), None => break },
                    _ = ping.tick() => None,
                    _ = sync.tick() => {
                        let Some(t) = weak.upgrade() else { break };
                        let token = t.sessions.load().map(|s| s.access_token);
                        let mut out = Vec::new();
                        t.lock().on_auth_sync(token.as_deref(), &mut out);
                        t.run(out);
                        continue;
                    }
                };
                let Some(t) = weak.upgrade() else { break };
                match input {
                    None => {
                        let mut out = Vec::new();
                        t.lock().ping(&mut out);
                        t.run(out);
                    }
                    Some(i) => t.handle(i),
                }
            }
        });
        let mut out = Vec::new();
        this.lock().start(&mut out);
        this.run(out);
        this
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PubSubCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<UserPubSubEvent> {
        self.events.subscribe()
    }

    pub fn status(&self) -> UserPubSubStatus {
        self.lock().status()
    }

    pub fn notify_session_changed(&self) {
        let _ = self.inputs.send(Input::SessionChanged);
    }

    pub fn emit_debug_event(
        &self,
        kind: EventKind,
        drop_id: Option<String>,
        current: Option<f64>,
        required: Option<f64>,
    ) -> UserPubSubEvent {
        let mut out = Vec::new();
        let event = self
            .lock()
            .debug_event(kind, drop_id, current, required, now_ms(), &mut out);
        self.run(out);
        event
    }

    fn handle(&self, input: Input) {
        let now = now_ms();
        let mut out = Vec::new();
        {
            let mut core = self.lock();
            match input {
                Input::Auth(generation, result) => core.on_auth(generation, result, now, &mut out),
                Input::Socket(generation, SocketEvent::Open) => {
                    core.on_socket_open(generation, &mut out)
                }
                Input::Socket(generation, SocketEvent::Text(text)) => {
                    core.on_socket_text(generation, &text, now, &mut out)
                }
                Input::Socket(generation, SocketEvent::Error(message)) => {
                    core.on_socket_error(generation, &message, now)
                }
                Input::Socket(generation, SocketEvent::Closed) => {
                    core.on_socket_closed(generation, &mut out)
                }
                Input::ReconnectDue => core.on_reconnect_due(&mut out),
                Input::SessionChanged => core.notify_session_changed(&mut out),
            }
        }
        self.run(out);
    }

    fn run(&self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::ResolveAuth { generation } => {
                    let tx = self.inputs.clone();
                    let http = self.http.clone();
                    let token = self
                        .sessions
                        .load()
                        .map(|s| s.access_token.trim().to_string());
                    tokio::spawn(async move {
                        let result = resolve_auth(&http, token).await;
                        let _ = tx.send(Input::Auth(generation, result));
                    });
                }
                Action::Connect { generation } => {
                    let tx = self.inputs.clone();
                    let sender = pubsub_ws::spawn(self.ws_url.clone(), move |ev| {
                        let _ = tx.send(Input::Socket(generation, ev));
                    });
                    *self.socket.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);
                }
                Action::Send { text } => {
                    if let Some(s) = self
                        .socket
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                    {
                        let _ = s.send(text);
                    }
                }
                Action::Close => {
                    *self.socket.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
                Action::ReconnectAfter { delay_ms } => {
                    let tx = self.inputs.clone();
                    let jitter = (uuid::Uuid::new_v4().as_bytes()[0] as u64) * 500 / 256;
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay_ms.max(0) as u64 + jitter))
                            .await;
                        let _ = tx.send(Input::ReconnectDue);
                    });
                }
                Action::Emit(event) => {
                    let _ = self.events.send(event);
                }
            }
        }
    }
}

async fn resolve_auth(http: &reqwest::Client, token: Option<String>) -> AuthResult {
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return AuthResult::Missing;
    };
    let res = match http
        .get(VALIDATE_URL)
        .header("Authorization", format!("OAuth {token}"))
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => return AuthResult::Failed(err.to_string()),
    };
    match res.status().as_u16() {
        401 => return AuthResult::Failed("Access token expired (401 from validate)".into()),
        s if !(200..300).contains(&s) => {
            return AuthResult::Failed(format!("Validate failed ({s})"))
        }
        _ => {}
    }
    match res.json::<Value>().await {
        Ok(data) => match string_value(data.get("user_id")) {
            Some(user_id) => AuthResult::Ok {
                user_id,
                access_token: token,
            },
            None => AuthResult::Missing,
        },
        Err(err) => AuthResult::Failed(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types() -> Vec<String> {
        PubSubOptions::default().notification_types
    }

    #[test]
    fn parses_drop_progress() {
        let msg = json!(json!({"type": "drop-progress", "data": {"drop_id": "drop-1", "current_progress_min": 7, "required_progress_min": 15}}).to_string());
        let e = parse_event(Some("user-drop-events.123"), Some(&msg), 123456, &types()).unwrap();
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            json!({"kind": "drop-progress", "at": 123456, "topic": "user-drop-events.123", "messageType": "drop-progress", "dropId": "drop-1", "currentProgressMin": 7.0, "requiredProgressMin": 15.0})
        );
    }

    #[test]
    fn parses_numeric_strings_and_objects() {
        let msg = json!(json!({"type": "drop-progress", "data": {"drop_id": "d", "current_progress_min": "7", "required_progress_min": "15"}}).to_string());
        let e = parse_event(Some("user-drop-events.1"), Some(&msg), 0, &types()).unwrap();
        assert_eq!(
            (e.current_progress_min, e.required_progress_min),
            (Some(7.0), Some(15.0))
        );
        let obj = json!({"type": "drop-progress", "data": {"drop_id": "drop-1", "current_progress_min": 9}});
        let e = parse_event(Some("user-drop-events.1"), Some(&obj), 0, &types()).unwrap();
        assert_eq!(e.drop_id.as_deref(), Some("drop-1"));
        assert_eq!(e.current_progress_min, Some(9.0));
    }

    #[test]
    fn parses_claims_and_filters_notifications() {
        let msg = json!(json!({"type": "drop-claim", "data": {"drop_id": "drop-2", "drop_instance_id": "instance-99"}}).to_string());
        let e = parse_event(Some("user-drop-events.1"), Some(&msg), 0, &types()).unwrap();
        assert_eq!(e.kind, EventKind::DropClaim);
        assert_eq!(e.drop_instance_id.as_deref(), Some("instance-99"));

        let ok = json!(json!({"type": "create-notification", "data": {"notification": {"id": "n", "type": "user_drop_reward_reminder_notification"}}}).to_string());
        let e = parse_event(Some("onsite-notifications.1"), Some(&ok), 0, &types()).unwrap();
        assert_eq!(
            e.notification_type.as_deref(),
            Some("user_drop_reward_reminder_notification")
        );
        let other = json!(
            json!({"type": "create-notification", "data": {"notification": {"type": "random"}}})
                .to_string()
        );
        assert!(parse_event(Some("onsite-notifications.1"), Some(&other), 0, &types()).is_none());
        assert!(parse_event(
            Some("user-drop-events.1"),
            Some(&json!("not json")),
            0,
            &types()
        )
        .is_none());
    }

    fn opts() -> PubSubOptions {
        PubSubOptions {
            reconnect_min_ms: 1_000,
            reconnect_max_ms: 60_000,
            auth_sync_interval_ms: 3_600_000,
            ..Default::default()
        }
    }

    fn auth_ok() -> AuthResult {
        AuthResult::Ok {
            user_id: "123".into(),
            access_token: "token".into(),
        }
    }

    /// Runs start → auth → open, returns the generation of the open socket.
    fn connect(core: &mut PubSubCore, out: &mut Vec<Action>) -> u64 {
        let gen = match out
            .iter()
            .rev()
            .find(|a| matches!(a, Action::ResolveAuth { .. }))
        {
            Some(Action::ResolveAuth { generation }) => *generation,
            _ => panic!("no auth request in {out:?}"),
        };
        out.clear();
        core.on_auth(gen, auth_ok(), 0, out);
        assert!(matches!(out.last(), Some(Action::Connect { .. })));
        core.on_socket_open(gen, out);
        gen
    }

    fn reject(core: &mut PubSubCore, gen: u64) -> Vec<Action> {
        let mut out = Vec::new();
        core.on_socket_text(
            gen,
            r#"{"type":"RESPONSE","error":"ERR_BADAUTH"}"#,
            0,
            &mut out,
        );
        out
    }

    fn reconnect_delay(out: &[Action]) -> i64 {
        out.iter()
            .find_map(|a| {
                if let Action::ReconnectAfter { delay_ms } = a {
                    Some(*delay_ms)
                } else {
                    None
                }
            })
            .expect("reconnect scheduled")
    }

    #[test]
    fn backs_off_exponentially_while_listen_is_rejected() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        let gen = connect(&mut core, &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Send { text } if text.contains("user-drop-events.123"))));

        let out1 = reject(&mut core, gen);
        assert!(out1.contains(&Action::Close));
        assert_eq!(reconnect_delay(&out1), 1_000);
        let mut out = Vec::new();
        core.on_reconnect_due(&mut out);
        let gen = connect(&mut core, &mut out);

        assert_eq!(reconnect_delay(&reject(&mut core, gen)), 2_000);
        let mut out = Vec::new();
        core.on_reconnect_due(&mut out);
        let gen = connect(&mut core, &mut out);
        reject(&mut core, gen);
        assert_eq!(core.status().reconnect_attempts, 3);
    }

    #[test]
    fn accepted_listen_resets_backoff() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        let gen = connect(&mut core, &mut out);
        reject(&mut core, gen);
        let mut out = Vec::new();
        core.on_reconnect_due(&mut out);
        let gen = connect(&mut core, &mut out);
        let mut out = Vec::new();
        core.on_socket_text(gen, r#"{"type":"RESPONSE","error":""}"#, 0, &mut out);
        assert_eq!(core.status().reconnect_attempts, 0);
        assert!(core.status().listening);
    }

    #[test]
    fn missing_pong_reconnects() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        let gen = connect(&mut core, &mut out);

        // Answered PINGs keep the socket.
        let mut out = Vec::new();
        core.ping(&mut out);
        assert!(matches!(&out[..], [Action::Send { text }] if text.contains("PING")));
        core.on_socket_text(gen, r#"{"type":"PONG"}"#, 0, &mut Vec::new());
        let mut out = Vec::new();
        core.ping(&mut out);
        assert!(!out.contains(&Action::Close));

        // No PONG before the next PING: the socket is half-open.
        let mut out = Vec::new();
        core.ping(&mut out);
        assert!(out.contains(&Action::Close));
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::ReconnectAfter { .. })));
        assert_eq!(core.status().connection_state, ConnState::Disconnected);
    }

    #[test]
    fn messages_become_events() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        let gen = connect(&mut core, &mut out);
        let inner =
            json!({"type": "drop-claim", "data": {"drop_id": "d", "drop_instance_id": "i"}})
                .to_string();
        let frame =
            json!({"type": "MESSAGE", "data": {"topic": "user-drop-events.123", "message": inner}})
                .to_string();
        let mut out = Vec::new();
        core.on_socket_text(gen, &frame, 5, &mut out);
        assert!(matches!(
            &out[..],
            [Action::Emit(UserPubSubEvent {
                kind: EventKind::DropClaim,
                at: 5,
                ..
            })]
        ));
        assert_eq!(core.status().events, 1);
        assert_eq!(core.status().last_message_at, Some(5));
        // Frames from an abandoned socket are ignored.
        let mut out = Vec::new();
        core.on_socket_text(gen - 1, &frame, 6, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn missing_session_waits_for_auth_sync() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        let Some(Action::ResolveAuth { generation }) = out.pop() else {
            panic!()
        };
        let mut out = Vec::new();
        core.on_auth(generation, AuthResult::Missing, 0, &mut out);
        assert_eq!(reconnect_delay(&out), 3_600_000);
        assert_eq!(core.status().state, PubSubState::Idle);
        assert_eq!(core.status().connection_state, ConnState::Disconnected);
    }

    #[test]
    fn token_change_reconnects() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        core.start(&mut out);
        connect(&mut core, &mut out);
        let mut out = Vec::new();
        core.on_auth_sync(Some("token"), &mut out);
        assert!(out.is_empty(), "same token: nothing to do");
        core.on_auth_sync(Some("other"), &mut out);
        assert!(out.contains(&Action::Close));
        assert!(out.iter().any(|a| matches!(a, Action::ResolveAuth { .. })));
        let mut out = Vec::new();
        core.on_auth_sync(None, &mut out);
        assert_eq!(core.status().state, PubSubState::Idle);
        assert_eq!(core.status().current_user_id, None);
    }

    #[test]
    fn debug_events_count() {
        let mut core = PubSubCore::new(opts());
        let mut out = Vec::new();
        let e = core.debug_event(
            EventKind::DropProgress,
            Some("drop-42".into()),
            Some(8.0),
            Some(15.0),
            9,
            &mut out,
        );
        assert_eq!(e.drop_id.as_deref(), Some("drop-42"));
        assert_eq!(e.topic, "user-drop-events.debug");
        assert_eq!(out.len(), 1);
        assert_eq!(core.status().events, 1);
        assert_eq!(core.status().last_message_at, Some(9));
    }

    /// End-to-end over a real local WebSocket: LISTEN goes out, a MESSAGE comes back
    /// as an event. Checks the tokio driver and the socket task, not just the core.
    #[tokio::test]
    async fn driver_listens_and_forwards_events_over_a_real_socket() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let listen = loop {
                if let Some(Ok(Message::Text(t))) = ws.next().await {
                    break t.to_string();
                }
            };
            ws.send(Message::text(r#"{"type":"RESPONSE","error":""}"#))
                .await
                .unwrap();
            let inner = json!({"type": "drop-progress", "data": {"drop_id": "d1", "current_progress_min": 3, "required_progress_min": 60}}).to_string();
            let frame = json!({"type": "MESSAGE", "data": {"topic": "user-drop-events.42", "message": inner}}).to_string();
            ws.send(Message::text(frame)).await.unwrap();
            // Keep the socket open until the test is done.
            let _ = ws.next().await;
            listen
        });

        let mut core = PubSubCore::new(PubSubOptions {
            ws_url: format!("ws://{addr}"),
            ..opts()
        });
        // Skip the HTTP validate step: feed the auth result directly.
        let mut out = Vec::new();
        core.start(&mut out);
        let Some(Action::ResolveAuth { generation }) = out.pop() else {
            panic!()
        };
        let mut out = Vec::new();
        core.on_auth(
            generation,
            AuthResult::Ok {
                user_id: "42".into(),
                access_token: "tok".into(),
            },
            0,
            &mut out,
        );

        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel::<Input>();
        let (events, mut events_rx) = broadcast::channel(8);
        let driver = UserPubSub {
            core: Arc::new(Mutex::new(core)),
            sessions: SessionStore::new(dir.path()),
            http: reqwest::Client::new(),
            inputs: tx,
            socket: Mutex::new(None),
            events,
            ws_url: format!("ws://{addr}"),
        };
        driver.run(out);
        let event = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                tokio::select! {
                    Some(input) = rx.recv() => driver.handle(input),
                    Ok(event) = events_rx.recv() => break event,
                }
            }
        })
        .await
        .expect("event within 5s");
        assert_eq!(event.kind, EventKind::DropProgress);
        assert_eq!(event.drop_id.as_deref(), Some("d1"));
        assert_eq!(event.current_progress_min, Some(3.0));
        assert!(driver.status().listening);
        driver.run(vec![Action::Close]);
        let listen = server.await.unwrap();
        assert!(listen.contains(r#""auth_token":"tok""#));
        assert!(listen.contains("onsite-notifications.42"));
    }
}
