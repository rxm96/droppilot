//! Port of `src/main/twitch/tracker.ts`: keeps the channel list of each game
//! fresh. `polling` refetches every time; `ws`/`hybrid` (default) fetch now and
//! then, and follow live viewer counts and stream up/down over PubSub
//! (`video-playback-by-id.<channel>`), spread over up to 8 sockets of 50 topics.
//! When the sockets keep failing it falls back to polling for 30 minutes.
//!
//! Split for testability: [`TrackerCore`] is a synchronous state machine that
//! takes events plus the current time and returns [`Action`]s; [`ChannelTracker`]
//! runs those actions (sockets, timers) on tokio.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};

#[cfg(test)]
use super::errors::TwitchError;
use super::errors::TwitchResult;
use super::js::now_ms;
use super::pubsub_ws::{self, SocketEvent};
use super::service::{ChannelInfo, TwitchService};

pub const PUBSUB_URL: &str = "wss://pubsub-edge.twitch.tv/v1";
const TOPIC_PREFIX: &str = "video-playback-by-id.";
pub const WS_TOPICS_LIMIT: usize = 50;
const MAX_WS_SOCKETS: usize = 8;
const DEFAULT_MAX_TRACKED_TOPICS: usize = 199;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackerMode {
    Polling,
    Ws,
    Hybrid,
}

pub fn normalize_tracker_mode(input: Option<&str>) -> TrackerMode {
    match input.unwrap_or("").trim().to_lowercase().as_str() {
        "ws" => TrackerMode::Ws,
        "polling" => TrackerMode::Polling,
        _ => TrackerMode::Hybrid,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnState {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackerState {
    Idle,
    Ok,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShardStatus {
    pub id: usize,
    pub connection_state: ConnState,
    pub subscriptions: usize,
    pub desired_subscriptions: usize,
    pub reconnect_attempts: u32,
    pub socket_open: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerStatus {
    pub mode: TrackerMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_mode: Option<TrackerMode>,
    pub state: TrackerState,
    pub last_request_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub last_error_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_message: Option<String>,
    pub requests: u64,
    pub failures: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_state: Option<ConnState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscriptions: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired_subscriptions: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic_limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reconnect_attempts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_until: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shards: Option<Vec<ShardStatus>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffSource {
    Ws,
    Fetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffReason {
    Snapshot,
    StreamUp,
    StreamDown,
    Viewers,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEvent {
    pub game: String,
    pub at: i64,
    pub source: DiffSource,
    pub reason: DiffReason,
    pub added: Vec<ChannelInfo>,
    pub removed_ids: Vec<String>,
    pub updated: Vec<ChannelInfo>,
}

/// `buildChannelListDiff`: `None` when nothing changed.
pub fn channel_list_diff(
    prev: &[ChannelInfo],
    next: &[ChannelInfo],
) -> Option<(Vec<ChannelInfo>, Vec<String>, Vec<ChannelInfo>)> {
    let prev_by_id: HashMap<&str, &ChannelInfo> = prev.iter().map(|c| (c.id.as_str(), c)).collect();
    let next_ids: HashSet<&str> = next.iter().map(|c| c.id.as_str()).collect();
    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut seen = HashSet::new();
    for c in next {
        if !seen.insert(c.id.as_str()) {
            continue;
        }
        match prev_by_id.get(c.id.as_str()) {
            None => added.push(c.clone()),
            Some(p) if *p != c => updated.push(c.clone()),
            _ => {}
        }
    }
    let mut removed = Vec::new();
    let mut seen = HashSet::new();
    for c in prev {
        if seen.insert(c.id.as_str()) && !next_ids.contains(c.id.as_str()) {
            removed.push(c.id.clone());
        }
    }
    if added.is_empty() && removed.is_empty() && updated.is_empty() {
        None
    } else {
        Some((added, removed, updated))
    }
}

fn topic_for(channel_id: &str) -> String {
    format!("{TOPIC_PREFIX}{channel_id}")
}

fn channel_from_topic(topic: Option<&str>) -> Option<String> {
    let id = topic?.strip_prefix(TOPIC_PREFIX)?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// The same string hash as the TS tracker (`hash * 31 + charCode`, unsigned 32-bit,
/// over UTF-16 code units), so channels land on the same shard.
pub fn hash_channel_id(id: &str) -> u32 {
    id.encode_utf16()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
}

pub fn nonce() -> String {
    let r = uuid::Uuid::new_v4().simple().to_string();
    format!("{}-{}", now_ms(), &r[..8])
}

fn jitter_ms() -> i64 {
    (uuid::Uuid::new_v4().as_bytes()[0] as i64) * 500 / 256
}

/// `viewers ?? viewer_count ?? viewers_count ?? view_count`, first finite non-negative number.
fn read_viewer_count(payload: &Value) -> Option<i64> {
    ["viewers", "viewer_count", "viewers_count", "view_count"]
        .iter()
        .filter_map(|k| payload.get(*k).and_then(Value::as_f64))
        .find(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as i64)
}

#[derive(Debug, Clone)]
pub struct TrackerOptions {
    pub mode: TrackerMode,
    pub ws_url: String,
    pub ping_interval_ms: i64,
    pub max_tracked_topics: usize,
    pub max_sockets: usize,
    pub refresh_ms: i64,
    pub fallback_poll_refresh_ms: i64,
    pub fallback_after_reconnect_attempts: u32,
    pub fallback_cooldown_ms: i64,
    pub offline_unsubscribe_grace_ms: i64,
}

impl Default for TrackerOptions {
    fn default() -> Self {
        Self {
            mode: TrackerMode::Hybrid,
            ws_url: PUBSUB_URL.into(),
            ping_interval_ms: 4 * 60_000,
            max_tracked_topics: DEFAULT_MAX_TRACKED_TOPICS,
            max_sockets: MAX_WS_SOCKETS,
            refresh_ms: 90_000,
            fallback_poll_refresh_ms: 25_000,
            fallback_after_reconnect_attempts: 8,
            fallback_cooldown_ms: 30 * 60_000,
            offline_unsubscribe_grace_ms: 3 * 60_000,
        }
    }
}

impl TrackerOptions {
    /// Applies the same lower/upper bounds as the TS constructor.
    fn clamped(mut self) -> Self {
        self.ping_interval_ms = self.ping_interval_ms.max(30_000);
        self.max_sockets = self.max_sockets.clamp(1, MAX_WS_SOCKETS);
        let hard_cap = (self.max_sockets * WS_TOPICS_LIMIT).min(MAX_WS_SOCKETS * WS_TOPICS_LIMIT);
        self.max_tracked_topics = self.max_tracked_topics.max(1).min(hard_cap);
        self.refresh_ms = self.refresh_ms.max(10_000);
        self.fallback_poll_refresh_ms = self.fallback_poll_refresh_ms.max(5_000);
        self.fallback_after_reconnect_attempts = self.fallback_after_reconnect_attempts.max(1);
        self.fallback_cooldown_ms = self.fallback_cooldown_ms.max(30_000);
        self.offline_unsubscribe_grace_ms = self.offline_unsubscribe_grace_ms.max(5_000);
        self
    }
}

/// What the driver has to do after the core changed state.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Open a socket for `shard`, tagged with `generation`.
    Connect {
        shard: usize,
        generation: u64,
    },
    Send {
        shard: usize,
        text: String,
    },
    Close {
        shard: usize,
    },
    ReconnectAfter {
        shard: usize,
        generation: u64,
        delay_ms: i64,
    },
    PruneAfter {
        channel_id: String,
        token: u64,
        delay_ms: i64,
    },
    FallbackEndsAfter {
        token: u64,
        delay_ms: i64,
    },
    Emit(DiffEvent),
}

#[derive(Debug, Default)]
struct Shard {
    state: Option<ConnState>,
    open: bool,
    /// Bumped on every new socket; events from older sockets are ignored.
    generation: u64,
    reconnect_pending: bool,
    reconnect_attempts: u32,
    subscribed: Vec<String>,
}

impl Shard {
    fn conn(&self) -> ConnState {
        self.state.unwrap_or(ConnState::Disconnected)
    }
    fn has_socket(&self) -> bool {
        self.conn() != ConnState::Disconnected
    }
}

pub struct TrackerCore {
    opts: TrackerOptions,
    state: TrackerState,
    last_request_at: Option<i64>,
    last_success_at: Option<i64>,
    last_error_at: Option<i64>,
    last_error_message: Option<String>,
    requests: u64,
    failures: u64,
    fallback_until: Option<i64>,
    fallback_token: u64,
    desired: Vec<String>,
    desired_by_shard: BTreeMap<usize, Vec<String>>,
    shard_by_channel: HashMap<String, usize>,
    game_channels: HashMap<String, Vec<ChannelInfo>>,
    game_refreshed_at: HashMap<String, i64>,
    game_channel_ids: HashMap<String, Vec<String>>,
    channel_details: HashMap<String, ChannelInfo>,
    channel_games: HashMap<String, Vec<String>>,
    offline_since: HashMap<String, i64>,
    /// Pending prune timer per channel: its token. Removing the entry cancels it.
    prune_tokens: HashMap<String, u64>,
    next_token: u64,
    shards: Vec<Shard>,
    disposed: bool,
}

impl TrackerCore {
    pub fn new(opts: TrackerOptions) -> Self {
        let opts = opts.clamped();
        let shards = (0..opts.max_sockets).map(|_| Shard::default()).collect();
        Self {
            opts,
            state: TrackerState::Idle,
            last_request_at: None,
            last_success_at: None,
            last_error_at: None,
            last_error_message: None,
            requests: 0,
            failures: 0,
            fallback_until: None,
            fallback_token: 0,
            desired: Vec::new(),
            desired_by_shard: BTreeMap::new(),
            shard_by_channel: HashMap::new(),
            game_channels: HashMap::new(),
            game_refreshed_at: HashMap::new(),
            game_channel_ids: HashMap::new(),
            channel_details: HashMap::new(),
            channel_games: HashMap::new(),
            offline_since: HashMap::new(),
            prune_tokens: HashMap::new(),
            next_token: 0,
            shards,
            disposed: false,
        }
    }

    pub fn mode(&self) -> TrackerMode {
        self.opts.mode
    }

    fn uses_ws(&self) -> bool {
        self.opts.mode != TrackerMode::Polling
    }

    fn token(&mut self) -> u64 {
        self.next_token += 1;
        self.next_token
    }

    fn fallback_active(&self, now: i64) -> bool {
        self.fallback_until.is_some_and(|until| now < until)
    }

    fn maybe_restore_ws(&mut self, now: i64) {
        if self.fallback_until.is_some_and(|until| now >= until) {
            self.fallback_until = None;
        }
    }

    fn mark_ok(&mut self, now: i64) {
        self.state = TrackerState::Ok;
        self.last_success_at = Some(now);
        self.last_error_message = None;
    }

    /// Step 1 of `getChannelsForGame`: a fresh cached list, or `None` to fetch.
    pub fn begin_request(
        &mut self,
        game: &str,
        now: i64,
        out: &mut Vec<Action>,
    ) -> Option<Vec<ChannelInfo>> {
        self.requests += 1;
        self.last_request_at = Some(now);
        if !self.uses_ws() {
            return None;
        }
        self.maybe_restore_ws(now);
        let window = if self.fallback_active(now) {
            self.opts.fallback_poll_refresh_ms
        } else {
            self.opts.refresh_ms
        };
        let cached = self.game_channels.get(game)?;
        let refreshed = self.game_refreshed_at.get(game).copied().unwrap_or(0);
        if now - refreshed >= window {
            return None;
        }
        let list = cached.clone();
        self.mark_ok(now);
        self.recompute_desired(now, out);
        Some(list)
    }

    /// Step 2 of `getChannelsForGame`: apply the fetch result.
    pub fn finish_request(
        &mut self,
        game: &str,
        result: TwitchResult<Vec<ChannelInfo>>,
        now: i64,
        out: &mut Vec<Action>,
    ) -> TwitchResult<Vec<ChannelInfo>> {
        match result {
            Ok(channels) => {
                self.mark_ok(now);
                let prev = self.game_channels.get(game).cloned().unwrap_or_default();
                if self.uses_ws() {
                    self.replace_game_channels(game, &channels, now);
                } else {
                    self.game_channels
                        .insert(game.to_string(), channels.clone());
                }
                let next = self.game_channels.get(game).cloned().unwrap_or_default();
                if let Some((added, removed_ids, updated)) = channel_list_diff(&prev, &next) {
                    out.push(Action::Emit(DiffEvent {
                        game: game.to_string(),
                        at: now,
                        source: DiffSource::Fetch,
                        reason: DiffReason::Snapshot,
                        added,
                        removed_ids,
                        updated,
                    }));
                }
                if self.uses_ws() {
                    self.recompute_desired(now, out);
                    Ok(next)
                } else {
                    Ok(channels)
                }
            }
            Err(err) => {
                self.state = TrackerState::Error;
                self.failures += 1;
                self.last_error_at = Some(now);
                self.last_error_message = Some(err.to_string());
                match self.game_channels.get(game) {
                    Some(cached) if self.uses_ws() => Ok(cached.clone()),
                    _ => Err(err),
                }
            }
        }
    }

    fn replace_game_channels(&mut self, game: &str, channels: &[ChannelInfo], now: i64) {
        let prev_ids = self.game_channel_ids.get(game).cloned().unwrap_or_default();
        let mut next_ids: Vec<String> = Vec::new();
        for c in channels {
            if c.id.is_empty() {
                continue;
            }
            if !next_ids.contains(&c.id) {
                next_ids.push(c.id.clone());
            }
            self.clear_offline_marker(&c.id);
            self.channel_details.insert(c.id.clone(), c.clone());
            let games = self.channel_games.entry(c.id.clone()).or_default();
            if !games.iter().any(|g| g == game) {
                games.push(game.to_string());
            }
        }
        for id in prev_ids {
            if next_ids.contains(&id) {
                continue;
            }
            let Some(games) = self.channel_games.get_mut(&id) else {
                continue;
            };
            games.retain(|g| g != game);
            if games.is_empty() {
                self.channel_games.remove(&id);
                self.clear_offline_marker(&id);
            }
        }
        self.game_channel_ids.insert(game.to_string(), next_ids);
        self.game_channels
            .insert(game.to_string(), channels.to_vec());
        self.game_refreshed_at.insert(game.to_string(), now);
    }

    fn is_subscribed(&self, id: &str) -> bool {
        self.shards
            .iter()
            .any(|s| s.subscribed.iter().any(|x| x == id))
    }

    fn recompute_desired(&mut self, now: i64, out: &mut Vec<Action>) {
        let mut all: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        // Iterate games in a stable order (TS Map keeps insertion order; any
        // stable order is fine because the result is sorted below).
        let mut games: Vec<&String> = self.game_channel_ids.keys().collect();
        games.sort();
        for g in games {
            for id in &self.game_channel_ids[g] {
                if seen.insert(id.clone()) {
                    all.push(id.clone());
                }
            }
        }
        struct Ranked {
            id: String,
            game_priority: i64,
            offline: bool,
            subscribed: bool,
            viewers: i64,
            name: String,
        }
        let mut ranked: Vec<Ranked> = all
            .into_iter()
            .map(|id| {
                let game_priority = self
                    .channel_games
                    .get(&id)
                    .map(|gs| {
                        gs.iter()
                            .map(|g| self.game_refreshed_at.get(g).copied().unwrap_or(0))
                            .max()
                            .unwrap_or(0)
                    })
                    .unwrap_or(0);
                let details = self.channel_details.get(&id);
                Ranked {
                    game_priority,
                    offline: self.offline_since.contains_key(&id),
                    subscribed: self.is_subscribed(&id),
                    viewers: details.map_or(0, |d| d.viewers),
                    name: details.map_or_else(|| id.clone(), |d| d.display_name.clone()),
                    id,
                }
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.game_priority
                .cmp(&a.game_priority)
                .then(a.offline.cmp(&b.offline))
                .then(b.subscribed.cmp(&a.subscribed))
                .then(b.viewers.cmp(&a.viewers))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.desired = ranked
            .into_iter()
            .take(self.opts.max_tracked_topics)
            .map(|r| r.id)
            .collect();
        self.sync_subscriptions(now, out);
    }

    fn assign_shards(&mut self) {
        let active = self
            .shards
            .len()
            .min(self.desired.len().div_ceil(WS_TOPICS_LIMIT));
        let mut by_shard: BTreeMap<usize, Vec<String>> =
            (0..active).map(|i| (i, Vec::new())).collect();
        if active == 0 {
            self.desired_by_shard = by_shard;
            self.shard_by_channel.clear();
            return;
        }
        let mut to_assign = Vec::new();
        for id in &self.desired {
            match self.shard_by_channel.get(id) {
                Some(&s) if s < active && by_shard[&s].len() < WS_TOPICS_LIMIT => {
                    by_shard.get_mut(&s).expect("active shard").push(id.clone());
                }
                _ => to_assign.push(id.clone()),
            }
        }
        for id in to_assign {
            let start = hash_channel_id(&id) as usize % active;
            let slot = (0..active)
                .map(|o| (start + o) % active)
                .find(|s| by_shard[s].len() < WS_TOPICS_LIMIT);
            match slot {
                Some(s) => {
                    by_shard.get_mut(&s).expect("active shard").push(id.clone());
                    self.shard_by_channel.insert(id, s);
                }
                None => {
                    self.shard_by_channel.remove(&id);
                }
            }
        }
        for (s, ids) in &by_shard {
            for id in ids {
                self.shard_by_channel.insert(id.clone(), *s);
            }
        }
        let desired: HashSet<&String> = self.desired.iter().collect();
        self.shard_by_channel.retain(|id, _| desired.contains(id));
        self.desired_by_shard = by_shard;
    }

    fn subscription_frames(kind: &str, ids: &[String]) -> Vec<String> {
        ids.chunks(WS_TOPICS_LIMIT)
            .map(|part| {
                json!({
                    "type": kind,
                    "nonce": nonce(),
                    "data": { "topics": part.iter().map(|id| topic_for(id)).collect::<Vec<_>>(), "auth_token": "" },
                })
                .to_string()
            })
            .collect()
    }

    fn disconnect_shard(&mut self, shard: usize, reset_attempts: bool, out: &mut Vec<Action>) {
        let s = &mut self.shards[shard];
        s.reconnect_pending = false;
        if s.open && !s.subscribed.is_empty() {
            for text in Self::subscription_frames("UNLISTEN", &s.subscribed) {
                out.push(Action::Send { shard, text });
            }
        }
        s.subscribed.clear();
        if reset_attempts {
            s.reconnect_attempts = 0;
        }
        let had_socket = s.has_socket();
        s.state = Some(ConnState::Disconnected);
        s.open = false;
        s.generation += 1;
        if had_socket {
            out.push(Action::Close { shard });
        }
    }

    fn sync_subscriptions(&mut self, now: i64, out: &mut Vec<Action>) {
        self.maybe_restore_ws(now);
        self.assign_shards();
        if self.fallback_active(now) {
            for i in 0..self.shards.len() {
                self.disconnect_shard(i, false, out);
            }
            return;
        }
        for i in 0..self.shards.len() {
            let desired = self.desired_by_shard.get(&i).cloned().unwrap_or_default();
            if desired.is_empty() {
                self.disconnect_shard(i, true, out);
                continue;
            }
            self.ensure_socket(i, now, out);
            if !self.shards[i].open {
                continue;
            }
            let shard = &mut self.shards[i];
            let to_unsub: Vec<String> = shard
                .subscribed
                .iter()
                .filter(|id| !desired.contains(id))
                .cloned()
                .collect();
            let to_sub: Vec<String> = desired
                .iter()
                .filter(|id| !shard.subscribed.contains(id))
                .cloned()
                .collect();
            if !to_unsub.is_empty() {
                for text in Self::subscription_frames("UNLISTEN", &to_unsub) {
                    out.push(Action::Send { shard: i, text });
                }
                shard.subscribed.retain(|id| !to_unsub.contains(id));
            }
            if !to_sub.is_empty() {
                for text in Self::subscription_frames("LISTEN", &to_sub) {
                    out.push(Action::Send { shard: i, text });
                }
                shard.subscribed.extend(to_sub);
            }
        }
    }

    fn ensure_socket(&mut self, shard: usize, now: i64, out: &mut Vec<Action>) {
        if self.disposed || !self.uses_ws() {
            return;
        }
        self.maybe_restore_ws(now);
        if self.fallback_active(now) {
            return;
        }
        if self.desired_by_shard.get(&shard).is_none_or(Vec::is_empty) {
            return;
        }
        let s = &mut self.shards[shard];
        if s.has_socket() {
            return;
        }
        s.state = Some(ConnState::Connecting);
        s.generation += 1;
        out.push(Action::Connect {
            shard,
            generation: s.generation,
        });
    }

    fn schedule_reconnect(&mut self, shard: usize, now: i64, out: &mut Vec<Action>) {
        if self.disposed {
            return;
        }
        self.maybe_restore_ws(now);
        if self.fallback_active(now) || self.desired_by_shard.get(&shard).is_none_or(Vec::is_empty)
        {
            return;
        }
        if self.shards[shard].reconnect_pending {
            return;
        }
        self.shards[shard].reconnect_attempts += 1;
        let attempts = self.shards[shard].reconnect_attempts;
        if attempts >= self.opts.fallback_after_reconnect_attempts {
            self.activate_fallback(
                format!(
                    "WS shard {} unavailable after {attempts} reconnect attempts",
                    shard + 1
                ),
                now,
                out,
            );
            return;
        }
        let backoff = (1_000i64 << attempts.min(5)).min(30_000);
        let s = &mut self.shards[shard];
        s.reconnect_pending = true;
        out.push(Action::ReconnectAfter {
            shard,
            generation: s.generation,
            delay_ms: backoff + jitter_ms(),
        });
    }

    /// A delayed reconnect fired.
    pub fn on_reconnect_due(
        &mut self,
        shard: usize,
        generation: u64,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        let s = &mut self.shards[shard];
        if s.generation != generation || !s.reconnect_pending {
            return;
        }
        s.reconnect_pending = false;
        self.ensure_socket(shard, now, out);
    }

    pub fn on_socket_open(
        &mut self,
        shard: usize,
        generation: u64,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        if self.shards[shard].generation != generation {
            return;
        }
        self.fallback_until = None;
        let desired = self
            .desired_by_shard
            .get(&shard)
            .cloned()
            .unwrap_or_default();
        let s = &mut self.shards[shard];
        s.reconnect_pending = false;
        s.state = Some(ConnState::Connected);
        s.open = true;
        s.reconnect_attempts = 0;
        s.subscribed.clear();
        self.mark_ok(now);
        if desired.is_empty() {
            return;
        }
        for text in Self::subscription_frames("LISTEN", &desired) {
            out.push(Action::Send { shard, text });
        }
        self.shards[shard].subscribed = desired;
    }

    pub fn on_socket_closed(
        &mut self,
        shard: usize,
        generation: u64,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        let s = &mut self.shards[shard];
        if s.generation != generation {
            return;
        }
        s.state = Some(ConnState::Disconnected);
        s.open = false;
        s.subscribed.clear();
        self.schedule_reconnect(shard, now, out);
    }

    pub fn on_socket_error(
        &mut self,
        shard: usize,
        generation: u64,
        message: &str,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        if self.shards[shard].generation != generation {
            return;
        }
        self.mark_ws_error(message.to_string(), now, out);
    }

    pub fn on_socket_text(
        &mut self,
        shard: usize,
        generation: u64,
        text: &str,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        if self.shards[shard].generation != generation {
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
            "PONG" => self.mark_ok(now),
            "RECONNECT" => {
                // Same as the socket closing: drop it and reconnect with backoff.
                out.push(Action::Close { shard });
                let s = &mut self.shards[shard];
                s.generation += 1;
                s.state = Some(ConnState::Disconnected);
                s.open = false;
                s.subscribed.clear();
                self.schedule_reconnect(shard, now, out);
            }
            "RESPONSE" => {
                if let Some(err) = envelope
                    .get("error")
                    .and_then(Value::as_str)
                    .filter(|e| !e.is_empty())
                {
                    self.mark_ws_error(format!("[shard {}] {err}", shard + 1), now, out);
                }
            }
            "MESSAGE" => {
                let topic = envelope.pointer("/data/topic").and_then(Value::as_str);
                let Some(channel_id) = channel_from_topic(topic) else {
                    return;
                };
                let message = envelope
                    .pointer("/data/message")
                    .and_then(Value::as_str)
                    .unwrap_or("{}");
                let Ok(payload) = serde_json::from_str::<Value>(message) else {
                    return;
                };
                self.apply_playback_update(&channel_id, &payload, now, out);
            }
            _ => {}
        }
    }

    fn apply_playback_update(
        &mut self,
        channel_id: &str,
        payload: &Value,
        now: i64,
        out: &mut Vec<Action>,
    ) {
        let Some(games) = self
            .channel_games
            .get(channel_id)
            .cloned()
            .filter(|g| !g.is_empty())
        else {
            return;
        };
        let kind = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let patch = |game: &str, reason, added, removed_ids, updated| {
            Action::Emit(DiffEvent {
                game: game.to_string(),
                at: now,
                source: DiffSource::Ws,
                reason,
                added,
                removed_ids,
                updated,
            })
        };
        if kind == "stream-down" {
            for game in &games {
                let Some(current) = self.game_channels.get_mut(game) else {
                    continue;
                };
                let before = current.len();
                current.retain(|c| c.id != channel_id);
                if current.len() != before {
                    out.push(patch(
                        game,
                        DiffReason::StreamDown,
                        vec![],
                        vec![channel_id.to_string()],
                        vec![],
                    ));
                }
            }
            self.mark_offline_pending_removal(channel_id, now, out);
            self.mark_ok(now);
            return;
        }
        if kind == "stream-up" {
            self.clear_offline_marker(channel_id);
            let Some(known) = self.channel_details.get(channel_id).cloned() else {
                return;
            };
            for game in &games {
                let current = self.game_channels.entry(game.clone()).or_default();
                if current.iter().any(|c| c.id == channel_id) {
                    continue;
                }
                current.push(known.clone());
                out.push(patch(
                    game,
                    DiffReason::StreamUp,
                    vec![known.clone()],
                    vec![],
                    vec![],
                ));
            }
            self.mark_ok(now);
            return;
        }
        let Some(viewers) = read_viewer_count(payload) else {
            return;
        };
        if let Some(known) = self.channel_details.get_mut(channel_id) {
            known.viewers = viewers;
        }
        self.clear_offline_marker(channel_id);
        for game in &games {
            let Some(current) = self.game_channels.get_mut(game) else {
                continue;
            };
            let mut changed = None;
            for c in current.iter_mut() {
                if c.id == channel_id && c.viewers != viewers {
                    c.viewers = viewers;
                    changed = Some(c.clone());
                }
            }
            if let Some(c) = changed {
                out.push(patch(game, DiffReason::Viewers, vec![], vec![], vec![c]));
            }
        }
        self.mark_ok(now);
    }

    fn clear_offline_marker(&mut self, id: &str) {
        self.offline_since.remove(id);
        self.prune_tokens.remove(id);
    }

    fn mark_offline_pending_removal(&mut self, id: &str, now: i64, out: &mut Vec<Action>) {
        self.offline_since.insert(id.to_string(), now);
        if self.prune_tokens.contains_key(id) {
            return;
        }
        let token = self.token();
        self.prune_tokens.insert(id.to_string(), token);
        out.push(Action::PruneAfter {
            channel_id: id.to_string(),
            token,
            delay_ms: self.opts.offline_unsubscribe_grace_ms,
        });
    }

    /// An offline channel's grace period ended: stop tracking it.
    pub fn on_prune_due(&mut self, id: &str, token: u64, now: i64, out: &mut Vec<Action>) {
        if self.disposed || self.prune_tokens.get(id) != Some(&token) {
            return;
        }
        self.prune_tokens.remove(id);
        self.offline_since.remove(id);
        let Some(games) = self.channel_games.remove(id).filter(|g| !g.is_empty()) else {
            return;
        };
        let mut changed = false;
        for game in games {
            if let Some(ids) = self.game_channel_ids.get_mut(&game) {
                let before = ids.len();
                ids.retain(|x| x != id);
                changed |= ids.len() != before;
            }
        }
        if changed {
            self.recompute_desired(now, out);
        }
    }

    fn mark_ws_error(&mut self, message: String, now: i64, out: &mut Vec<Action>) {
        self.state = TrackerState::Error;
        self.failures += 1;
        self.last_error_at = Some(now);
        let rejected = is_twitch_rejection(&message);
        self.last_error_message = Some(message.clone());
        if rejected {
            self.activate_fallback(format!("WS rejected by Twitch ({message})"), now, out);
        }
    }

    fn activate_fallback(&mut self, reason: String, now: i64, out: &mut Vec<Action>) {
        if self.disposed {
            return;
        }
        self.fallback_until = Some(now + self.opts.fallback_cooldown_ms);
        self.last_error_at = Some(now);
        self.last_error_message = Some(reason);
        for i in 0..self.shards.len() {
            self.disconnect_shard(i, false, out);
        }
        self.fallback_token += 1;
        out.push(Action::FallbackEndsAfter {
            token: self.fallback_token,
            delay_ms: self.opts.fallback_cooldown_ms,
        });
    }

    pub fn on_fallback_end(&mut self, token: u64, now: i64, out: &mut Vec<Action>) {
        if token != self.fallback_token {
            return;
        }
        self.fallback_until = None;
        if !self.desired.is_empty() {
            self.sync_subscriptions(now, out);
        }
    }

    /// Send a PING on every open socket.
    pub fn ping(&self, out: &mut Vec<Action>) {
        for (shard, s) in self.shards.iter().enumerate() {
            if s.open {
                out.push(Action::Send {
                    shard,
                    text: r#"{"type":"PING"}"#.into(),
                });
            }
        }
    }

    pub fn clear_tracked_channels(&mut self, now: i64, out: &mut Vec<Action>) {
        self.prune_tokens.clear();
        self.offline_since.clear();
        self.game_channels.clear();
        self.game_refreshed_at.clear();
        self.game_channel_ids.clear();
        self.channel_details.clear();
        self.channel_games.clear();
        self.desired.clear();
        self.desired_by_shard.clear();
        self.shard_by_channel.clear();
        if self.uses_ws() {
            self.sync_subscriptions(now, out);
        }
    }

    pub fn dispose(&mut self, out: &mut Vec<Action>) {
        self.disposed = true;
        self.fallback_token += 1;
        self.prune_tokens.clear();
        self.offline_since.clear();
        for i in 0..self.shards.len() {
            let s = &mut self.shards[i];
            s.reconnect_pending = false;
            s.subscribed.clear();
            s.open = false;
            s.generation += 1;
            if s.has_socket() {
                out.push(Action::Close { shard: i });
            }
            s.state = Some(ConnState::Disconnected);
        }
        self.desired_by_shard.clear();
    }

    pub fn status(&self, now: i64) -> TrackerStatus {
        let mut status = TrackerStatus {
            mode: self.opts.mode,
            effective_mode: None,
            state: self.state,
            last_request_at: self.last_request_at,
            last_success_at: self.last_success_at,
            last_error_at: self.last_error_at,
            last_error_message: self.last_error_message.clone(),
            requests: self.requests,
            failures: self.failures,
            connection_state: None,
            subscriptions: None,
            desired_subscriptions: None,
            topic_limit: None,
            reconnect_attempts: None,
            fallback_active: None,
            fallback_until: None,
            shards: None,
        };
        if !self.uses_ws() {
            return status;
        }
        let fallback = self.fallback_active(now);
        let states: Vec<ConnState> = self.shards.iter().map(Shard::conn).collect();
        status.effective_mode = Some(if fallback {
            TrackerMode::Polling
        } else {
            TrackerMode::Ws
        });
        status.connection_state = Some(if states.contains(&ConnState::Connected) {
            ConnState::Connected
        } else if states.contains(&ConnState::Connecting) {
            ConnState::Connecting
        } else {
            ConnState::Disconnected
        });
        status.subscriptions = Some(self.shards.iter().map(|s| s.subscribed.len()).sum());
        status.desired_subscriptions = Some(self.desired.len());
        status.topic_limit = Some(self.opts.max_tracked_topics);
        status.reconnect_attempts = Some(
            self.shards
                .iter()
                .map(|s| s.reconnect_attempts)
                .max()
                .unwrap_or(0),
        );
        status.fallback_active = Some(fallback);
        status.fallback_until = Some(if fallback { self.fallback_until } else { None });
        status.shards = Some(
            self.shards
                .iter()
                .enumerate()
                .map(|(i, s)| ShardStatus {
                    id: i + 1,
                    connection_state: s.conn(),
                    subscriptions: s.subscribed.len(),
                    desired_subscriptions: self.desired_by_shard.get(&i).map_or(0, Vec::len),
                    reconnect_attempts: s.reconnect_attempts,
                    socket_open: s.open,
                })
                .collect(),
        );
        status
    }
}

/// Twitch error codes look like `ERR_BADAUTH`; those mean "stop trying for a while".
fn is_twitch_rejection(message: &str) -> bool {
    let lower = message.to_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while let Some(pos) = lower[i..].find("err_") {
        let start = i + pos;
        let boundary_before =
            start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let rest = &bytes[start + 4..];
        let tail = rest
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        if boundary_before && tail > 0 {
            return true;
        }
        i = start + 4;
    }
    false
}

// ---------------------------------------------------------------------------
// Driver: runs the core's actions on tokio.

enum Input {
    Socket(usize, u64, SocketEvent),
    ReconnectDue(usize, u64),
    PruneDue(String, u64),
    FallbackEnd(u64),
}

pub struct ChannelTracker {
    core: Arc<Mutex<TrackerCore>>,
    service: Arc<TwitchService>,
    inputs: mpsc::UnboundedSender<Input>,
    sockets: Arc<Mutex<HashMap<usize, mpsc::UnboundedSender<String>>>>,
    diffs: broadcast::Sender<DiffEvent>,
    ws_url: String,
}

impl ChannelTracker {
    /// Must be called inside a tokio runtime.
    pub fn new(service: Arc<TwitchService>, opts: TrackerOptions) -> Arc<Self> {
        let ping_ms = opts.ping_interval_ms.max(30_000) as u64;
        let ws_url = opts.ws_url.clone();
        let core = Arc::new(Mutex::new(TrackerCore::new(opts)));
        let (tx, mut rx) = mpsc::unbounded_channel::<Input>();
        let (diffs, _) = broadcast::channel(64);
        let tracker = Arc::new(Self {
            core,
            service,
            inputs: tx,
            sockets: Arc::new(Mutex::new(HashMap::new())),
            diffs,
            ws_url,
        });
        let weak = Arc::downgrade(&tracker);
        tokio::spawn(async move {
            let mut ping = tokio::time::interval(Duration::from_millis(ping_ms));
            ping.tick().await;
            loop {
                tokio::select! {
                    input = rx.recv() => {
                        let Some(input) = input else { break };
                        let Some(t) = weak.upgrade() else { break };
                        t.handle_input(input);
                    }
                    _ = ping.tick() => {
                        let Some(t) = weak.upgrade() else { break };
                        let mut out = Vec::new();
                        t.lock().ping(&mut out);
                        t.run(out);
                    }
                }
            }
        });
        tracker
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TrackerCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mode(&self) -> TrackerMode {
        self.lock().mode()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DiffEvent> {
        self.diffs.subscribe()
    }

    pub fn status(&self) -> TrackerStatus {
        self.lock().status(now_ms())
    }

    pub async fn channels_for_game(&self, game: &str) -> TwitchResult<Vec<ChannelInfo>> {
        let mut out = Vec::new();
        let cached = self.lock().begin_request(game, now_ms(), &mut out);
        if let Some(list) = cached {
            self.run(out);
            return Ok(list);
        }
        let result = self.service.channels_for_game(game).await;
        let result = self.lock().finish_request(game, result, now_ms(), &mut out);
        self.run(out);
        result
    }

    pub fn clear_tracked_channels(&self) {
        let mut out = Vec::new();
        self.lock().clear_tracked_channels(now_ms(), &mut out);
        self.run(out);
    }

    pub fn dispose(&self) {
        let mut out = Vec::new();
        self.lock().dispose(&mut out);
        self.run(out);
    }

    fn handle_input(&self, input: Input) {
        let now = now_ms();
        let mut out = Vec::new();
        {
            let mut core = self.lock();
            match input {
                Input::Socket(shard, generation, SocketEvent::Open) => {
                    core.on_socket_open(shard, generation, now, &mut out)
                }
                Input::Socket(shard, generation, SocketEvent::Text(text)) => {
                    core.on_socket_text(shard, generation, &text, now, &mut out)
                }
                Input::Socket(shard, generation, SocketEvent::Error(msg)) => {
                    core.on_socket_error(shard, generation, &msg, now, &mut out)
                }
                Input::Socket(shard, generation, SocketEvent::Closed) => {
                    core.on_socket_closed(shard, generation, now, &mut out)
                }
                Input::ReconnectDue(shard, generation) => {
                    core.on_reconnect_due(shard, generation, now, &mut out)
                }
                Input::PruneDue(id, token) => core.on_prune_due(&id, token, now, &mut out),
                Input::FallbackEnd(token) => core.on_fallback_end(token, now, &mut out),
            }
        }
        self.run(out);
    }

    fn after(&self, delay_ms: i64, input: Input) {
        let tx = self.inputs.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms.max(0) as u64)).await;
            let _ = tx.send(input);
        });
    }

    fn run(&self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Connect { shard, generation } => {
                    let tx = self.inputs.clone();
                    let outgoing = pubsub_ws::spawn(self.ws_url.clone(), move |ev| {
                        let _ = tx.send(Input::Socket(shard, generation, ev));
                    });
                    self.sockets
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(shard, outgoing);
                }
                Action::Send { shard, text } => {
                    if let Some(s) = self
                        .sockets
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&shard)
                    {
                        let _ = s.send(text);
                    }
                }
                Action::Close { shard } => {
                    // Dropping the sender makes the socket task close the connection.
                    self.sockets
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&shard);
                }
                Action::ReconnectAfter {
                    shard,
                    generation,
                    delay_ms,
                } => self.after(delay_ms, Input::ReconnectDue(shard, generation)),
                Action::PruneAfter {
                    channel_id,
                    token,
                    delay_ms,
                } => self.after(delay_ms, Input::PruneDue(channel_id, token)),
                Action::FallbackEndsAfter { token, delay_ms } => {
                    self.after(delay_ms, Input::FallbackEnd(token))
                }
                Action::Emit(event) => {
                    let _ = self.diffs.send(event);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(n: usize, game: &str) -> Vec<ChannelInfo> {
        (0..n)
            .map(|i| {
                let id = (10_000_000 + i).to_string();
                ChannelInfo {
                    stream_id: Some(format!("stream-{id}")),
                    display_name: format!("Channel {}", i + 1),
                    login: format!("channel_{}", i + 1),
                    title: format!("Title {}", i + 1),
                    viewers: 5_000 - i as i64,
                    language: Some("en".into()),
                    thumbnail: Some(String::new()),
                    game: game.into(),
                    id,
                }
            })
            .collect()
    }

    fn opts(max_sockets: usize, max_topics: usize) -> TrackerOptions {
        TrackerOptions {
            mode: TrackerMode::Ws,
            max_sockets,
            max_tracked_topics: max_topics,
            refresh_ms: 60_000,
            ..Default::default()
        }
    }

    /// Opens every socket the core asked for.
    fn open_all(core: &mut TrackerCore, actions: &[Action], now: i64) -> Vec<Action> {
        let mut out = Vec::new();
        for a in actions {
            if let Action::Connect { shard, generation } = a {
                core.on_socket_open(*shard, *generation, now, &mut out);
            }
        }
        out
    }

    #[test]
    fn normalizes_modes() {
        assert_eq!(normalize_tracker_mode(Some("ws")), TrackerMode::Ws);
        assert_eq!(normalize_tracker_mode(Some("  WS  ")), TrackerMode::Ws);
        assert_eq!(
            normalize_tracker_mode(Some("polling")),
            TrackerMode::Polling
        );
        assert_eq!(normalize_tracker_mode(Some("hybrid")), TrackerMode::Hybrid);
        assert_eq!(normalize_tracker_mode(Some("x")), TrackerMode::Hybrid);
        assert_eq!(normalize_tracker_mode(None), TrackerMode::Hybrid);
    }

    #[test]
    fn hash_matches_ts() {
        // (0*31+'1')=49, 49*31+'2'=1569
        assert_eq!(hash_channel_id("12"), 1569);
        assert_eq!(hash_channel_id(""), 0);
    }

    #[test]
    fn caps_topics_and_spreads_over_shards() {
        let mut core = TrackerCore::new(opts(2, 55));
        let mut out = Vec::new();
        assert!(core.begin_request("G", 0, &mut out).is_none());
        let list = core
            .finish_request("G", Ok(channels(80, "G")), 0, &mut out)
            .unwrap();
        assert_eq!(list.len(), 80);
        let connects = out
            .iter()
            .filter(|a| matches!(a, Action::Connect { .. }))
            .count();
        assert_eq!(connects, 2);
        let after_open = open_all(&mut core, &out, 1);
        let listens = after_open
            .iter()
            .filter(|a| matches!(a, Action::Send { text, .. } if text.contains("LISTEN")))
            .count();
        assert_eq!(listens, 2);
        let s = core.status(1);
        assert_eq!(s.effective_mode, Some(TrackerMode::Ws));
        assert_eq!(s.connection_state, Some(ConnState::Connected));
        assert_eq!(s.topic_limit, Some(55));
        assert_eq!(s.desired_subscriptions, Some(55));
        assert_eq!(s.subscriptions, Some(55));
        let shards = s.shards.unwrap();
        assert_eq!(shards.len(), 2);
        assert!(shards
            .iter()
            .all(|x| x.desired_subscriptions <= 50 && x.subscriptions <= 50));
        // Highest viewer counts are tracked first.
        assert!(core.is_subscribed("10000000"));
        assert!(!core.is_subscribed("10000079"));
    }

    #[test]
    fn falls_back_to_polling_after_reconnect_budget() {
        let mut o = opts(1, 199);
        o.mode = TrackerMode::Hybrid;
        o.fallback_after_reconnect_attempts = 1;
        let mut core = TrackerCore::new(o);
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(8, "G")), 0, &mut out)
            .unwrap();
        let Some(Action::Connect { shard, generation }) = out
            .iter()
            .find(|a| matches!(a, Action::Connect { .. }))
            .cloned()
        else {
            panic!("no connect")
        };
        let mut out = Vec::new();
        core.on_socket_closed(shard, generation, 1, &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::FallbackEndsAfter { .. })));
        let s = core.status(1);
        assert_eq!(s.mode, TrackerMode::Hybrid);
        assert_eq!(s.effective_mode, Some(TrackerMode::Polling));
        assert_eq!(s.fallback_active, Some(true));
        assert!(s.reconnect_attempts.unwrap() >= 1);
        // While falling back, the cache refreshes every 25s instead of 60s.
        let mut out = Vec::new();
        assert!(core.begin_request("G", 26_000, &mut out).is_none());
    }

    #[test]
    fn clearing_unsubscribes_everything() {
        let mut core = TrackerCore::new(opts(2, 55));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(80, "G")), 0, &mut out)
            .unwrap();
        open_all(&mut core, &out, 1);
        assert_eq!(core.status(1).subscriptions, Some(55));
        let mut out = Vec::new();
        core.clear_tracked_channels(2, &mut out);
        let s = core.status(2);
        assert_eq!(s.subscriptions, Some(0));
        assert_eq!(s.desired_subscriptions, Some(0));
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Send { text, .. } if text.contains("UNLISTEN"))));
        assert!(out.iter().any(|a| matches!(a, Action::Close { .. })));
    }

    #[test]
    fn fresh_cache_is_served_without_fetching() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(3, "G")), 1_000, &mut out)
            .unwrap();
        assert_eq!(
            core.begin_request("G", 30_000, &mut out).map(|l| l.len()),
            Some(3)
        );
        assert!(core.begin_request("G", 61_000, &mut out).is_none());
    }

    #[test]
    fn fetch_errors_fall_back_to_cache() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        let err = core.finish_request("G", Err(TwitchError::Other("boom".into())), 0, &mut out);
        assert!(err.is_err());
        core.finish_request("G", Ok(channels(2, "G")), 0, &mut out)
            .unwrap();
        let ok = core.finish_request("G", Err(TwitchError::Other("boom".into())), 0, &mut out);
        assert_eq!(ok.unwrap().len(), 2);
        assert_eq!(core.status(0).state, TrackerState::Error);
    }

    #[test]
    fn snapshot_diff_is_emitted_once() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(2, "G")), 0, &mut out)
            .unwrap();
        let diffs: Vec<&DiffEvent> = out
            .iter()
            .filter_map(|a| {
                if let Action::Emit(d) = a {
                    Some(d)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].added.len(), 2);
        assert_eq!(diffs[0].reason, DiffReason::Snapshot);
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(2, "G")), 100_000, &mut out)
            .unwrap();
        assert!(!out.iter().any(|a| matches!(a, Action::Emit(_))));
    }

    fn playback(
        core: &mut TrackerCore,
        gen: u64,
        channel: &str,
        msg: Value,
        now: i64,
    ) -> Vec<Action> {
        let text = json!({"type": "MESSAGE", "data": {"topic": topic_for(channel), "message": msg.to_string()}}).to_string();
        let mut out = Vec::new();
        core.on_socket_text(0, gen, &text, now, &mut out);
        out
    }

    #[test]
    fn live_updates_patch_the_list_and_prune_offline_channels() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(2, "G")), 0, &mut out)
            .unwrap();
        let gen = core.shards[0].generation;
        open_all(&mut core, &out, 0);

        let out = playback(
            &mut core,
            gen,
            "10000000",
            json!({"type": "viewcount", "viewers": 7}),
            1,
        );
        assert!(matches!(
            &out[..],
            [Action::Emit(DiffEvent {
                reason: DiffReason::Viewers,
                ..
            })]
        ));
        assert_eq!(core.game_channels["G"][0].viewers, 7);

        let out = playback(
            &mut core,
            gen,
            "10000000",
            json!({"type": "stream-down"}),
            2,
        );
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Emit(DiffEvent {
                reason: DiffReason::StreamDown,
                ..
            })
        )));
        let (id, token) = out
            .iter()
            .find_map(|a| {
                if let Action::PruneAfter {
                    channel_id, token, ..
                } = a
                {
                    Some((channel_id.clone(), *token))
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(core.game_channels["G"].len(), 1);

        // Back up before the grace ends: the prune is cancelled.
        let out = playback(&mut core, gen, "10000000", json!({"type": "stream-up"}), 3);
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Emit(DiffEvent {
                reason: DiffReason::StreamUp,
                ..
            })
        )));
        let mut out = Vec::new();
        core.on_prune_due(&id, token, 200_000, &mut out);
        assert_eq!(core.desired.len(), 2);

        // Down again and the grace runs out: the channel is no longer tracked.
        let out = playback(
            &mut core,
            gen,
            "10000000",
            json!({"type": "stream-down"}),
            4,
        );
        let token = out
            .iter()
            .find_map(|a| {
                if let Action::PruneAfter { token, .. } = a {
                    Some(*token)
                } else {
                    None
                }
            })
            .unwrap();
        let mut out = Vec::new();
        core.on_prune_due(&id, token, 200_000, &mut out);
        assert_eq!(core.desired, vec!["10000001".to_string()]);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Send { text, .. } if text.contains("UNLISTEN"))));
    }

    #[test]
    fn stale_socket_events_are_ignored() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(2, "G")), 0, &mut out)
            .unwrap();
        let mut out = Vec::new();
        core.on_socket_open(0, 999, 0, &mut out);
        assert!(out.is_empty());
        assert_eq!(core.status(0).connection_state, Some(ConnState::Connecting));
    }

    #[test]
    fn listen_rejection_switches_to_polling() {
        let mut core = TrackerCore::new(opts(1, 10));
        let mut out = Vec::new();
        core.finish_request("G", Ok(channels(2, "G")), 0, &mut out)
            .unwrap();
        let gen = core.shards[0].generation;
        open_all(&mut core, &out, 0);
        let mut out = Vec::new();
        core.on_socket_text(
            0,
            gen,
            r#"{"type":"RESPONSE","error":"ERR_BADAUTH"}"#,
            1,
            &mut out,
        );
        assert_eq!(core.status(1).fallback_active, Some(true));
        assert!(is_twitch_rejection("x ERR_BADMESSAGE y"));
        assert!(!is_twitch_rejection("timeout"));
        assert!(!is_twitch_rejection("xerr_abc"));
    }

    #[test]
    fn polling_mode_has_no_sockets() {
        let mut core = TrackerCore::new(TrackerOptions {
            mode: TrackerMode::Polling,
            ..Default::default()
        });
        let mut out = Vec::new();
        assert!(core.begin_request("G", 0, &mut out).is_none());
        core.finish_request("G", Ok(channels(3, "G")), 0, &mut out)
            .unwrap();
        assert!(!out.iter().any(|a| matches!(a, Action::Connect { .. })));
        assert!(
            core.begin_request("G", 1, &mut out).is_none(),
            "polling always refetches"
        );
        assert!(core.status(0).shards.is_none());
    }
}
