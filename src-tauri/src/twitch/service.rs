//! The high-level Twitch operations (inventory, channels, claim, watch ping, live drop progress).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};

use super::client::{TwitchClient, TwitchUser};
use super::errors::{codes, TwitchError, TwitchResult};
use super::js::{arr, at, is_truthy_flag, js_number, now_ms, parse_iso_ms, str_at, trimmed};
use super::playlist;
use super::utils::{self, CampaignInfo, ChannelFilters, InventoryStatus};

const DIRECTORY_PAGE_GAME_HASHES: &[&str] = &[
    "86bcceb4e8b1a51256ff8eed8bd8aae4acacf80d737efe904f84f3aeadf8cafd",
    "76cb069d835b8a02914c08dc42c421d0dafda8af5b113a3f19141824b901402f",
    "98a996c3c3ebb1ba4fd65d6671c6028d7ee8d615cb540b0731b3db2a911d3649",
];
const DIRECTORY_GAME_REDIRECT_HASH: &str =
    "1f0300090caceec51f33c5e20647aceff9017f740f223c3c532ba6fa59f6b6cc";
const PLAYBACK_ACCESS_TOKEN_HASH: &str =
    "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9";
const CLAIM_DROP_REWARDS_HASH: &str =
    "a455deea71bdc9015b78eb49f4acfbce8baa7ccbedd28e549bb025bd0f751930";
const DROP_CURRENT_SESSION_HASH: &str =
    "4d06b702d25d652afb9ef835d2a550031f1cf762b193523a92166f40ea3d142b";
const INVENTORY_HASH: &str = "8337eb8541b314040b0edde0c09c5c7a2783ba1960aa9edfbf3bac16d0fec404";
const VIEWER_DROPS_DASHBOARD_HASH: &str =
    "c16bb890cc8ce7647a96ee69cd313d423a378a3dedadf630a1017cde18975feb";
const AVAILABLE_DROPS_HASH: &str =
    "782dad0f032942260171d2d80a654f88bdd0c5a9dddc392e9bc92218a0f42d20";
const STREAM_INFO_HASH: &str = "198492e0857f6aedead9665c81c5a06d67b25b58034649687124083ff288597d";
/// How many allowed channels of a restricted campaign are asked for directly.
pub const MAX_ALLOWED_CHANNEL_LOOKUPS: usize = 100;
const WATCH_FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CAMPAIGN_PAGES: usize = 20;
const CHUNK: usize = 20;

/// One drop. Also the engine's input; `Deserialize`/`Default` let tests and
/// the UI bridge build partial items like the TS `Partial<InventoryItem>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InventoryItem {
    pub id: String,
    pub game: String,
    pub title: String,
    pub required_minutes: f64,
    pub earned_minutes: f64,
    pub status: InventoryStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign_image_url: Option<String>,
    pub linked: bool,
    pub campaign_has_badge_or_emote: bool,
    /// The drop itself gives a badge or an emote. Those are Twitch's own rewards
    /// and need no linked game account.
    pub has_badge_or_emote: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    pub excluded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign_id: Option<String>,
    pub is_claimable: bool,
    pub blocked: bool,
    pub blocking_reason_hints: Vec<String>,
    /// Shared, not copied: the engine clones items a lot, and a drop can allow
    /// thousands of channels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_channel_ids: Option<Arc<[String]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_channel_logins: Option<Arc<[String]>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelInfo {
    /// Broadcaster id.
    pub id: String,
    pub display_name: String,
    pub login: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
    pub title: String,
    pub viewers: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    pub game: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InventoryBundle {
    pub items: Vec<InventoryItem>,
    pub campaigns: Vec<CampaignInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriorityPlan {
    pub order: Vec<String>,
    pub available_games: Vec<String>,
    pub missing_priority: Vec<String>,
    pub total_active_drops: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimResult {
    pub ok: bool,
    pub status: String,
    pub claim_id: String,
    /// Twitch took the claim but handed nothing out: the game account is not
    /// linked. The drop stays unclaimed, and the same claim gets the same answer.
    pub needs_account_link: bool,
}

impl ClaimResult {
    /// Twitch had the drop as claimed before this call: the call claimed nothing.
    pub fn already_claimed(&self) -> bool {
        is_already_claimed(&self.status)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropProgress {
    pub drop_id: String,
    pub current_minutes_watched: f64,
    pub required_minutes_watched: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_name: Option<String>,
}

/// Parses `DirectoryPage_Game` into channels with drops enabled.
pub fn parse_directory_channels(res: &Value, game_name: &str) -> Vec<ChannelInfo> {
    arr(res, &["data", "game", "streams", "edges"])
        .iter()
        .filter_map(|e| at(e, &["node"]))
        .filter(|n| {
            at(n, &["broadcaster", "broadcastSettings", "isDropsEnabled"])
                != Some(&Value::Bool(false))
        })
        .map(|n| {
            let b = |k: &str| str_at(n, &["broadcaster", k]);
            ChannelInfo {
                id: b("id")
                    .or_else(|| str_at(n, &["id"]))
                    .unwrap_or("")
                    .to_string(),
                stream_id: str_at(n, &["id"]).map(str::to_string),
                display_name: b("displayName")
                    .or_else(|| b("login"))
                    .unwrap_or("unknown")
                    .to_string(),
                login: b("login")
                    .or_else(|| b("displayName"))
                    .unwrap_or("")
                    .to_string(),
                title: str_at(n, &["broadcaster", "broadcastSettings", "title"])
                    .unwrap_or("")
                    .to_string(),
                viewers: js_number(n.get("viewersCount")).unwrap_or(0.0) as i64,
                language: Some(b("language").unwrap_or("").to_string()),
                thumbnail: str_at(n, &["previewImageURL"]).map(str::to_string),
                game: game_name.to_string(),
            }
        })
        .filter(|c| !c.id.is_empty() && !c.login.is_empty())
        .collect()
}

fn same_login(a: &str, b: &str) -> bool {
    let a = a.trim();
    !a.is_empty() && a.eq_ignore_ascii_case(b.trim())
}

/// Whether the list has a channel the campaign allows (by id or login).
pub fn has_allowed_channel(channels: &[ChannelInfo], allowed: &ChannelFilters) -> bool {
    channels.iter().any(|c| {
        allowed.ids.iter().any(|id| id.trim() == c.id)
            || allowed.logins.iter().any(|l| same_login(l, &c.login))
    })
}

/// The allowed channels to ask Twitch about one by one. The directory page only
/// has the biggest streams of a game, so the channels of a restricted campaign
/// are often not on it. Nothing to ask when the campaign allows every channel or
/// the page already has an allowed one; else the first
/// `MAX_ALLOWED_CHANNEL_LOOKUPS` allowed logins.
pub fn allowed_logins_to_look_up(
    channels: &[ChannelInfo],
    allowed: &ChannelFilters,
) -> Vec<String> {
    if has_allowed_channel(channels, allowed) {
        return vec![];
    }
    let mut logins: Vec<String> = Vec::new();
    for login in allowed.logins.iter().map(|l| l.trim().to_lowercase()) {
        if !login.is_empty() && !logins.contains(&login) {
            logins.push(login);
        }
        if logins.len() == MAX_ALLOWED_CHANNEL_LOOKUPS {
            break;
        }
    }
    logins
}

/// Parses one `VideoPlayerStreamInfoOverlayChannel` answer: the channel, when it
/// is live with `game_name`. Offline channels and other games give `None`.
pub fn parse_stream_info(entry: &Value, game_name: &str) -> Option<ChannelInfo> {
    let user = at(entry, &["data", "user"])?;
    let stream = at(user, &["stream"]).filter(|s| s.is_object())?;
    let wanted = game_name.trim().to_lowercase();
    let same_game = ["displayName", "name"].iter().any(|k| {
        str_at(user, &["broadcastSettings", "game", k])
            .is_some_and(|g| !wanted.is_empty() && g.trim().to_lowercase() == wanted)
    });
    let id = str_at(user, &["id"]).filter(|s| !s.is_empty())?;
    let login = str_at(user, &["login"]).filter(|s| !s.is_empty())?;
    same_game.then(|| ChannelInfo {
        id: id.to_string(),
        stream_id: str_at(stream, &["id"]).map(str::to_string),
        display_name: str_at(user, &["displayName"]).unwrap_or(login).to_string(),
        login: login.to_string(),
        title: str_at(user, &["broadcastSettings", "title"])
            .unwrap_or("")
            .to_string(),
        viewers: js_number(stream.get("viewersCount")).unwrap_or(0.0) as i64,
        language: Some(String::new()),
        thumbnail: None,
        game: game_name.to_string(),
    })
}

/// `list` plus the channels of `extra` that are not in it yet (by id).
pub fn merge_channels(mut list: Vec<ChannelInfo>, extra: Vec<ChannelInfo>) -> Vec<ChannelInfo> {
    for c in extra {
        if !list.iter().any(|x| x.id == c.id) {
            list.push(c);
        }
    }
    list
}

/// Claim answers that count as success.
pub fn claim_status(res: &Value) -> Option<String> {
    str_at(res, &["data", "claimDropRewards", "status"])
        .or_else(|| str_at(res, &["data", "claimDropRewards", "payload", "status"]))
        .or_else(|| str_at(res, &["data", "claimDropRewards", "error"]))
        .map(str::to_string)
}

pub fn is_claim_ok(status: Option<&str>) -> bool {
    status.is_some_and(|s| s == "ELIGIBLE_FOR_ALL" || is_already_claimed(s))
}

/// Claim answers for a drop that was claimed before the call.
pub fn is_already_claimed(status: &str) -> bool {
    matches!(status, "DROP_INSTANCE_ALREADY_CLAIMED" | "ALREADY_CLAIMED")
}

/// Whether a claim answer says "eligible, but link your game account first".
/// Twitch answers `ELIGIBLE_FOR_ALL` for such a drop and claims nothing: the
/// inventory keeps it as ready to claim, so only `isUserAccountConnected` tells.
pub fn claim_needs_account_link(res: &Value) -> bool {
    at(res, &["data", "claimDropRewards", "isUserAccountConnected"]) == Some(&Value::Bool(false))
        && claim_status(res).as_deref() == Some("ELIGIBLE_FOR_ALL")
}

pub fn parse_drop_progress(res: &Value) -> Option<DropProgress> {
    let session = at(res, &["data", "currentUser", "dropCurrentSession"])?;
    let drop_id = trimmed(session, &["dropID"])?;
    let num = |k: &str| {
        js_number(session.get(k))
            .filter(|n| n.is_finite())
            .map_or(0.0, |n| n.max(0.0))
    };
    let channel_id = at(session, &["channel", "id"]).and_then(|v| match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    });
    Some(DropProgress {
        drop_id: drop_id.to_string(),
        current_minutes_watched: num("currentMinutesWatched"),
        required_minutes_watched: num("requiredMinutesWatched"),
        channel_id,
        game_name: str_at(session, &["game", "name"])
            .or_else(|| str_at(session, &["game", "displayName"]))
            .map(str::to_string),
    })
}

/// Inventory/dashboard lists hold either `{node}` edges or bare nodes.
fn normalize_edge(edge: &Value) -> Value {
    match edge {
        Value::Null => json!({}),
        Value::Object(o) if o.contains_key("id") => json!({ "node": edge }),
        other => other.clone(),
    }
}

#[derive(Debug, Default)]
pub struct CampaignEdges {
    pub edges: Vec<Value>,
    pub claimed_benefit_ids: utils::ClaimedBenefits,
}

/// Merges the Inventory answer and dashboard pages into one list of edges, keyed by
/// campaign id in first-seen order. Pure so it can be tested on recorded answers.
pub struct EdgeCollector {
    order: Vec<String>,
    by_id: HashMap<String, Value>,
    pub claimed_benefit_ids: utils::ClaimedBenefits,
    statuses: Vec<String>,
}

impl EdgeCollector {
    pub fn new(available_statuses: &[&str]) -> Self {
        Self {
            order: Vec::new(),
            by_id: HashMap::new(),
            claimed_benefit_ids: utils::ClaimedBenefits::new(),
            statuses: available_statuses
                .iter()
                .map(|s| s.to_uppercase())
                .collect(),
        }
    }

    fn put(&mut self, id: String, edge: Value) {
        if !self.by_id.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.by_id.insert(id, edge);
    }

    pub fn add_inventory(&mut self, inv: &Value) {
        let root = at(inv, &["data", "currentUser", "inventory"]);
        let root = root.unwrap_or(&Value::Null);
        let in_progress = arr(root, &["dropCampaignsInProgress"]);
        let all = arr(root, &["dropCampaigns"]);
        for raw in in_progress.iter().chain(all.iter()) {
            let edge = normalize_edge(raw);
            if let Some(id) = str_at(&edge, &["node", "id"]).filter(|s| !s.is_empty()) {
                self.put(id.to_string(), edge);
            }
        }
        for entry in arr(root, &["gameEventDrops"]) {
            if let Some(id) = trimmed(entry, &["id"]) {
                let awarded_at = parse_iso_ms(str_at(entry, &["lastAwardedAt"]));
                self.claimed_benefit_ids.insert(id.to_string(), awarded_at);
            }
        }
    }

    /// Adds one ViewerDropsDashboard page. Returns the cursor of the next page.
    pub fn add_dashboard_page(&mut self, page: &Value) -> Option<String> {
        let campaigns = at(page, &["data", "currentUser", "dropCampaigns"]);
        let (raw, connection) = match campaigns {
            Some(Value::Array(list)) => (list.as_slice(), None),
            Some(conn) => (arr(conn, &["edges"]), Some(conn)),
            None => (&[][..], None),
        };
        for raw_edge in raw {
            let edge = normalize_edge(raw_edge);
            if !self.statuses.is_empty() {
                let status = str_at(&edge, &["node", "status"])
                    .unwrap_or("")
                    .to_uppercase();
                if !self.statuses.contains(&status) {
                    continue;
                }
            }
            let Some(id) = str_at(&edge, &["node", "id"])
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            else {
                continue;
            };
            let next = match self.by_id.get(&id) {
                Some(existing) => {
                    utils::merge_primary_data(Some(existing), Some(&edge), &mut Vec::new())
                        .unwrap_or(edge)
                }
                None => edge,
            };
            self.put(id, next);
        }
        let info = connection.and_then(|c| at(c, &["pageInfo"]))?;
        if info.get("hasNextPage").and_then(Value::as_bool) == Some(true) {
            str_at(info, &["endCursor"])
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        }
    }

    pub fn finish(mut self) -> CampaignEdges {
        let edges = self
            .order
            .iter()
            .filter_map(|id| self.by_id.remove(id))
            .collect();
        CampaignEdges {
            edges,
            claimed_benefit_ids: self.claimed_benefit_ids,
        }
    }
}

/// `buildInventoryItems`: one item per drop of each campaign that has drops.
pub fn build_inventory_items(
    detailed: &[Value],
    claimed: &utils::ClaimedBenefits,
    now: i64,
) -> Vec<InventoryItem> {
    let mut items = Vec::new();
    for campaign in detailed {
        let Some(drops) = campaign.get("timeBasedDrops").and_then(Value::as_array) else {
            continue;
        };
        let game = Some(utils::campaign_game_name(campaign.get("game")))
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| "Unknown game".into());
        let linked = is_truthy_flag(at(campaign, &["self", "isAccountConnected"]));
        let starts_at = str_at(campaign, &["startAt"]);
        let ends_at = str_at(campaign, &["endAt"]);
        let not_started = parse_iso_ms(starts_at).is_some_and(|s| now < s);
        let expired = parse_iso_ms(ends_at).is_some_and(|e| now > e);
        let campaign_image_url = utils::campaign_image_url(campaign);
        let has_badge = drops.iter().any(utils::drop_has_badge_or_emote);
        let within_window = utils::is_within_claim_window(ends_at, now);
        let campaign_id = str_at(campaign, &["id"]).filter(|s| !s.is_empty());

        let claimed_drop_ids: HashSet<String> = drops
            .iter()
            .filter(|d| {
                is_truthy_flag(at(d, &["self", "isClaimed"]))
                    || utils::has_claimed_benefit(claimed, d)
            })
            .filter_map(|d| {
                str_at(d, &["id"])
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
            })
            .collect();

        for drop in drops {
            let filters = utils::allowed_channel_filters(campaign, Some(drop));
            let watched = js_number(at(drop, &["self", "currentMinutesWatched"])).unwrap_or(0.0);
            let raw_status = utils::drop_raw_status(drop, false);
            let instance_id = str_at(drop, &["self", "dropInstanceID"])
                .or_else(|| str_at(drop, &["self", "dropInstanceId"]))
                .filter(|s| !s.is_empty());
            let benefit_claimed = utils::has_claimed_benefit(claimed, drop);
            let is_claimed = is_truthy_flag(at(drop, &["self", "isClaimed"])) || benefit_claimed;
            let required = utils::pick_required_minutes(drop);
            let state = utils::normalize_drop_watch_state(
                drop,
                raw_status,
                required,
                watched,
                benefit_claimed,
            );
            let prerequisites = utils::precondition_drop_ids(drop);
            let missing: Vec<String> = prerequisites
                .into_iter()
                .filter(|id| !claimed_drop_ids.contains(id))
                .collect();
            let hints = utils::blocking_reason_hints(&utils::BlockingInput {
                linked,
                campaign_not_started: not_started,
                campaign_expired: expired,
                missing_prerequisite_drop_ids: &missing,
                has_preconditions_met: at(drop, &["self", "hasPreconditionsMet"]),
                progress_done: state.progress_done,
                drop_instance_id: instance_id,
                within_claim_window: within_window,
                is_claimed,
                subscription_required: utils::is_unmet_subscription_drop(drop),
            });
            let blocked = hints.iter().any(|r| utils::is_blocking_hint(r));
            let drop_id = str_at(drop, &["id"]).filter(|s| !s.is_empty());
            let can_fallback = campaign_id.is_some() && drop_id.is_some();
            // Twitch hands a reward out only to a linked game account (see
            // `claim_needs_account_link`). Badges and emotes are Twitch's own.
            let drop_has_badge = utils::drop_has_badge_or_emote(drop);
            let is_claimable = (instance_id.is_some() || can_fallback)
                && (linked || drop_has_badge)
                && !is_claimed
                && state.status != InventoryStatus::Claimed
                && state.progress_done
                && within_window
                && !blocked;
            items.push(InventoryItem {
                id: drop_id.unwrap_or("").to_string(),
                game: game.clone(),
                title: str_at(drop, &["name"]).unwrap_or("").to_string(),
                required_minutes: required,
                earned_minutes: state.earned_minutes,
                status: state.status,
                image_url: utils::drop_image_url(drop),
                campaign_image_url: campaign_image_url.clone(),
                linked,
                campaign_has_badge_or_emote: has_badge,
                has_badge_or_emote: drop_has_badge,
                campaign_status: str_at(campaign, &["status"]).map(str::to_string),
                campaign_name: str_at(campaign, &["name"]).map(str::to_string),
                starts_at: starts_at.map(str::to_string),
                ends_at: ends_at.map(str::to_string),
                excluded: false,
                drop_instance_id: instance_id.map(str::to_string),
                campaign_id: campaign_id.map(str::to_string),
                is_claimable,
                blocked,
                blocking_reason_hints: hints,
                allowed_channel_ids: (!filters.ids.is_empty()).then(|| filters.ids.into()),
                allowed_channel_logins: (!filters.logins.is_empty()).then(|| filters.logins.into()),
            });
        }
    }
    items
}

pub struct TwitchService {
    client: TwitchClient,
    /// Media playlist URL of the stream being watched: (login, url).
    watch_playlist: Mutex<Option<(String, String)>>,
}

impl TwitchService {
    pub fn new(client: TwitchClient) -> Self {
        Self {
            client,
            watch_playlist: Mutex::new(None),
        }
    }

    pub fn client(&self) -> &TwitchClient {
        &self.client
    }

    fn playlist_cache(&self) -> std::sync::MutexGuard<'_, Option<(String, String)>> {
        self.watch_playlist
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Drop all per-account caches; call whenever the signed-in account changes.
    pub fn reset_user_state(&self) {
        self.client.reset_user_state();
        *self.playlist_cache() = None;
    }

    async fn gql(&self, body: &Value, context: &str) -> TwitchResult<Value> {
        self.client.gql(body).await.map_err(|err| match err {
            TwitchError::Other(message) => TwitchError::service(
                codes::GQL_FAILED,
                format!("GQL failed ({context}): {message}"),
            ),
            other => other,
        })
    }

    /// Like `gql` for a batch, but entries with `errors` are logged and left out.
    /// Fails only on transport errors or when every entry failed.
    async fn gql_batch(&self, body: &Value, context: &str) -> TwitchResult<Value> {
        let answer = self.client.gql_batch(body).await.map_err(|err| match err {
            TwitchError::Other(message) => TwitchError::service(
                codes::GQL_FAILED,
                format!("GQL failed ({context}): {message}"),
            ),
            other => other,
        })?;
        if let Some(first) = answer.skipped.first() {
            eprintln!(
                "[gql] {context}: skipped {} of {} batch entries: {first}",
                answer.skipped.len(),
                answer.skipped.len() + answer.entries.len()
            );
        }
        Ok(Value::Array(answer.entries))
    }

    pub async fn profile(&self) -> TwitchResult<TwitchUser> {
        self.client.user().await.map_err(|err| {
            if err.is_auth() {
                err
            } else {
                TwitchError::service(codes::PROFILE_FETCH_FAILED, "Profile fetch failed")
            }
        })
    }

    pub async fn inventory_bundle(&self) -> TwitchResult<InventoryBundle> {
        let edges = self
            .fetch_campaign_edges(true, &["ACTIVE", "UPCOMING"])
            .await?;
        if edges.edges.is_empty() {
            return Ok(InventoryBundle {
                items: vec![],
                campaigns: vec![],
            });
        }
        let detailed = self.enrich_campaigns(&edges.edges).await?;
        let now = now_ms();
        Ok(InventoryBundle {
            items: build_inventory_items(&detailed, &edges.claimed_benefit_ids, now),
            campaigns: utils::build_campaign_summaries(&detailed, &edges.claimed_benefit_ids, now),
        })
    }

    pub async fn resolve_game_slug(&self, name: &str) -> TwitchResult<Option<String>> {
        let res = self
            .gql(
                &utils::persisted_query(
                    "DirectoryGameRedirect",
                    DIRECTORY_GAME_REDIRECT_HASH,
                    json!({ "name": name }),
                ),
                "DirectoryGameRedirect",
            )
            .await?;
        Ok(["slug", "displayName", "name"]
            .iter()
            .find_map(|k| str_at(&res, &["data", "game", k]))
            .map(str::to_string))
    }

    /// The live drops channels of a game: the 20 biggest streams of its directory
    /// and, for a campaign restricted to `allowed` channels that are not among
    /// them, the allowed channels that are live with the game.
    pub async fn channels_for_game(
        &self,
        game_name: &str,
        allowed: &ChannelFilters,
    ) -> TwitchResult<Vec<ChannelInfo>> {
        let channels = self.directory_channels(game_name).await?;
        let logins = allowed_logins_to_look_up(&channels, allowed);
        if logins.is_empty() {
            return Ok(channels);
        }
        match self.live_allowed_channels(game_name, &logins).await {
            Ok(extra) => Ok(merge_channels(channels, extra)),
            Err(err) if err.is_auth() => Err(err),
            // The directory list is still good: better that than no list at all.
            Err(err) => {
                eprintln!("[channels] allowed channel lookup failed for {game_name}: {err}");
                Ok(channels)
            }
        }
    }

    async fn directory_channels(&self, game_name: &str) -> TwitchResult<Vec<ChannelInfo>> {
        let slug = self
            .resolve_game_slug(game_name)
            .await?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                TwitchError::service(
                    codes::GAME_SLUG_MISSING,
                    format!("Game slug missing for {game_name}"),
                )
            })?;
        let variables = json!({
            "limit": 20,
            "slug": slug,
            "imageWidth": 70,
            "includeCostreaming": false,
            "options": {
                "broadcasterLanguages": [],
                "freeformTags": null,
                "includeRestricted": ["SUB_ONLY_LIVE"],
                "recommendationsContext": { "platform": "web" },
                "sort": "VIEWER_COUNT",
                "systemFilters": ["DROPS_ENABLED"],
                "tags": [],
                "requestID": "COD-CHANNEL-FETCH",
            },
            "sortTypeIsRecency": false,
        });
        let mut res = None;
        let mut last_not_found = None;
        for sha in DIRECTORY_PAGE_GAME_HASHES {
            match self
                .gql(
                    &utils::persisted_query("DirectoryPage_Game", sha, variables.clone()),
                    "DirectoryPage_Game",
                )
                .await
            {
                Ok(v) => {
                    res = Some(v);
                    break;
                }
                Err(err) if utils::is_persisted_query_not_found(&err.to_string()) => {
                    last_not_found = Some(err)
                }
                Err(err) => return Err(err),
            }
        }
        let res = match (res, last_not_found) {
            (Some(r), _) => r,
            (None, Some(err)) => return Err(err),
            (None, None) => {
                return Err(TwitchError::service(
                    codes::GQL_FAILED,
                    "DirectoryPage_Game failed: no successful persisted query",
                ))
            }
        };
        Ok(self
            .keep_drop_channels(parse_directory_channels(&res, game_name))
            .await)
    }

    /// Extra eligibility check: keep only channels that really have drop campaigns.
    /// When the check fails or finds none, the list stays as it is.
    async fn keep_drop_channels(&self, channels: Vec<ChannelInfo>) -> Vec<ChannelInfo> {
        let ids: Vec<String> = channels.iter().map(|c| c.id.clone()).collect();
        match self.channels_with_available_drops(&ids).await {
            Ok(eligible) if !eligible.is_empty() => channels
                .into_iter()
                .filter(|c| eligible.contains(&c.id))
                .collect(),
            _ => channels,
        }
    }

    /// Asks for each login's stream and keeps the channels that are live with the game.
    async fn live_allowed_channels(
        &self,
        game_name: &str,
        logins: &[String],
    ) -> TwitchResult<Vec<ChannelInfo>> {
        let mut live = Vec::new();
        for chunk in logins.chunks(CHUNK) {
            let payload: Vec<Value> = chunk
                .iter()
                .map(|login| {
                    utils::persisted_query(
                        "VideoPlayerStreamInfoOverlayChannel",
                        STREAM_INFO_HASH,
                        json!({ "channel": login }),
                    )
                })
                .collect();
            let res = self
                .gql_batch(
                    &Value::Array(payload),
                    "VideoPlayerStreamInfoOverlayChannel",
                )
                .await?;
            let entries: Vec<&Value> = match &res {
                Value::Array(a) => a.iter().collect(),
                other => vec![other],
            };
            let found = entries
                .into_iter()
                .filter_map(|e| parse_stream_info(e, game_name))
                .collect();
            live = merge_channels(live, found);
        }
        if live.is_empty() {
            return Ok(live);
        }
        Ok(self.keep_drop_channels(live).await)
    }

    async fn channels_with_available_drops(&self, ids: &[String]) -> TwitchResult<HashSet<String>> {
        let mut eligible = HashSet::new();
        for chunk in ids.chunks(CHUNK) {
            let payload: Vec<Value> = chunk
                .iter()
                .map(|id| {
                    utils::persisted_query(
                        "DropsHighlightService_AvailableDrops",
                        AVAILABLE_DROPS_HASH,
                        json!({ "channelID": id }),
                    )
                })
                .collect();
            let res = self
                .gql_batch(
                    &Value::Array(payload),
                    "DropsHighlightService_AvailableDrops",
                )
                .await?;
            let list: Vec<&Value> = match &res {
                Value::Array(a) => a.iter().collect(),
                other => vec![other],
            };
            for entry in list {
                let Some(channel) = at(entry, &["data", "channel"]) else {
                    continue;
                };
                let id = str_at(channel, &["id"]).filter(|s| !s.is_empty());
                if let Some(id) = id {
                    if !arr(channel, &["viewerDropCampaigns"]).is_empty() {
                        eligible.insert(id.to_string());
                    }
                }
            }
        }
        Ok(eligible)
    }

    pub async fn claim_drop(
        &self,
        drop_instance_id: Option<&str>,
        drop_id: Option<&str>,
        campaign_id: Option<&str>,
    ) -> TwitchResult<ClaimResult> {
        let claim_id = match drop_instance_id.filter(|s| !s.is_empty()) {
            Some(id) => Some(id.to_string()),
            None => match (
                drop_id.filter(|s| !s.is_empty()),
                campaign_id.filter(|s| !s.is_empty()),
            ) {
                (Some(d), Some(c)) => {
                    let user = self.client.validate_info().await?.user_id;
                    (!user.is_empty()).then(|| format!("{user}#{c}#{d}"))
                }
                _ => None,
            },
        };
        let claim_id = claim_id
            .ok_or_else(|| TwitchError::service(codes::CLAIM_MISSING_ID, "Claim id missing"))?;
        let body = utils::persisted_query(
            "DropsPage_ClaimDropRewards",
            CLAIM_DROP_REWARDS_HASH,
            json!({ "input": { "dropInstanceID": claim_id } }),
        );
        let res = self.gql(&body, "DropsPage_ClaimDropRewards").await?;
        let status = claim_status(&res);
        if !is_claim_ok(status.as_deref()) {
            return Err(TwitchError::service(
                codes::CLAIM_FAILED,
                match &status {
                    Some(s) => format!("Claim failed: {s}"),
                    None => "Claim failed".into(),
                },
            ));
        }
        Ok(ClaimResult {
            ok: true,
            status: status.unwrap_or_default(),
            claim_id,
            needs_account_link: claim_needs_account_link(&res),
        })
    }

    /// Simulates watching `login` so Twitch credits drop minutes. Call every ~20s.
    /// Fetches the lowest-quality media playlist and sends a HEAD per segment.
    /// `renew` drops the cached playlist, so Twitch sees a new playback session.
    pub async fn send_watch_ping(&self, login: &str, renew: bool) -> TwitchResult<()> {
        let login = login.trim().to_lowercase();
        if login.is_empty() {
            return Err(TwitchError::service(
                codes::WATCH_MISSING_LOGIN,
                "Watch login missing",
            ));
        }
        // A cached playlist dies when the stream restarts or the token expires:
        // on failure resolve a fresh one once before giving up.
        let segments = match self.watch_segments(&login, renew).await? {
            Some(s) => Some(s),
            None => self.watch_segments(&login, true).await?,
        };
        let segments = segments.filter(|s| !s.is_empty()).ok_or_else(|| {
            TwitchError::service(
                codes::WATCH_PING_FAILED,
                "Watch ping failed (no stream segments)",
            )
        })?;
        let ua = self.client.stream_user_agent();
        for url in segments {
            let res = self
                .client
                .http()
                .head(&url)
                .header("User-Agent", &ua)
                .timeout(WATCH_FETCH_TIMEOUT)
                .send()
                .await?;
            if !res.status().is_success() {
                *self.playlist_cache() = None;
                return Err(TwitchError::service(
                    codes::WATCH_PING_FAILED,
                    format!(
                        "Watch ping failed (segment HEAD status={})",
                        res.status().as_u16()
                    ),
                ));
            }
        }
        Ok(())
    }

    async fn watch_segments(
        &self,
        login: &str,
        force_resolve: bool,
    ) -> TwitchResult<Option<Vec<String>>> {
        let cached = if force_resolve {
            None
        } else {
            self.playlist_cache()
                .as_ref()
                .filter(|(l, _)| l == login)
                .map(|(_, u)| u.clone())
        };
        let url = match &cached {
            Some(u) => u.clone(),
            None => self.resolve_watch_playlist_url(login).await?,
        };
        *self.playlist_cache() = Some((login.to_string(), url.clone()));
        let res = self
            .client
            .http()
            .get(&url)
            .header("User-Agent", self.client.stream_user_agent())
            .timeout(WATCH_FETCH_TIMEOUT)
            .send()
            .await?;
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        let error = playlist::playlist_error(&body)
            .or_else(|| (!status.is_success()).then(|| format!("HTTP {}", status.as_u16())));
        let Some(error) = error else {
            return Ok(Some(playlist::segment_urls(&body)));
        };
        *self.playlist_cache() = None;
        if cached.is_some() {
            return Ok(None);
        }
        Err(TwitchError::service(
            codes::WATCH_PING_FAILED,
            format!("Watch ping failed (media playlist: {error})"),
        ))
    }

    async fn resolve_watch_playlist_url(&self, login: &str) -> TwitchResult<String> {
        let token = self
            .gql(
                &utils::persisted_query(
                    "PlaybackAccessToken",
                    PLAYBACK_ACCESS_TOKEN_HASH,
                    json!({ "isLive": true, "isVod": false, "login": login, "platform": "web", "playerType": "site", "vodID": "" }),
                ),
                "PlaybackAccessToken",
            )
            .await?;
        let value = str_at(&token, &["data", "streamPlaybackAccessToken", "value"])
            .filter(|s| !s.is_empty());
        let sig = str_at(&token, &["data", "streamPlaybackAccessToken", "signature"])
            .filter(|s| !s.is_empty());
        let (Some(value), Some(sig)) = (value, sig) else {
            return Err(TwitchError::service(
                codes::WATCH_MISSING_IDS,
                "Watch playback token missing",
            ));
        };
        let res = self
            .client
            .http()
            .get(playlist::usher_playlist_url(login, value, sig))
            .header("User-Agent", self.client.stream_user_agent())
            .timeout(WATCH_FETCH_TIMEOUT)
            .send()
            .await?;
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        let error = playlist::playlist_error(&body)
            .or_else(|| (!status.is_success()).then(|| format!("HTTP {}", status.as_u16())));
        if let Some(error) = error {
            // usher answers 404 ("Can not find channel") when the channel is offline.
            if status.as_u16() == 404 {
                return Err(TwitchError::service(
                    codes::WATCH_OFFLINE,
                    "Watch stream offline",
                ));
            }
            return Err(TwitchError::service(
                codes::WATCH_PING_FAILED,
                format!("Watch ping failed (usher: {error})"),
            ));
        }
        playlist::lowest_quality_variant_url(&body).ok_or_else(|| {
            TwitchError::service(
                codes::WATCH_PING_FAILED,
                "Watch ping failed (no playlist variants)",
            )
        })
    }

    /// Live drop progress for the watched channel (DropCurrentSessionContext).
    /// `None` when Twitch has no session for it or the call fails: the caller then
    /// keeps its estimate. Needs the channel id, or Twitch always answers null.
    pub async fn drop_progress(&self, channel_id: &str) -> Option<DropProgress> {
        let channel_id = channel_id.trim();
        if channel_id.is_empty() {
            return None;
        }
        let body = utils::persisted_query(
            "DropCurrentSessionContext",
            DROP_CURRENT_SESSION_HASH,
            json!({ "channelID": channel_id, "channelLogin": "" }),
        );
        let res = self.gql(&body, "DropCurrentSessionContext").await.ok()?;
        parse_drop_progress(&res)
    }

    async fn fetch_campaign_edges(
        &self,
        include_available: bool,
        statuses: &[&str],
    ) -> TwitchResult<CampaignEdges> {
        let mut collector = EdgeCollector::new(statuses);
        let inv = self
            .gql(
                &utils::persisted_query(
                    "Inventory",
                    INVENTORY_HASH,
                    json!({ "fetchRewardCampaigns": true }),
                ),
                "Inventory",
            )
            .await?;
        collector.add_inventory(&inv);
        if include_available {
            let mut cursor: Option<String> = None;
            for _ in 0..MAX_CAMPAIGN_PAGES {
                let mut vars = json!({ "fetchRewardCampaigns": false, "first": 100 });
                if let Some(c) = &cursor {
                    vars["after"] = json!(c);
                }
                let page = self
                    .gql(
                        &utils::persisted_query(
                            "ViewerDropsDashboard",
                            VIEWER_DROPS_DASHBOARD_HASH,
                            vars,
                        ),
                        "ViewerDropsDashboard",
                    )
                    .await?;
                cursor = collector.add_dashboard_page(&page);
                if cursor.is_none() {
                    break;
                }
            }
        }
        Ok(collector.finish())
    }

    async fn enrich_campaigns(&self, edges: &[Value]) -> TwitchResult<Vec<Value>> {
        let mut order: Vec<String> = Vec::new();
        let mut by_id: HashMap<String, Value> = HashMap::new();
        for edge in edges {
            if let Some(node) = at(edge, &["node"]) {
                if let Some(id) = str_at(node, &["id"]).filter(|s| !s.is_empty()) {
                    if !by_id.contains_key(id) {
                        order.push(id.to_string());
                    }
                    by_id.insert(id.to_string(), node.clone());
                }
            }
        }
        let ids: Vec<String> = order
            .iter()
            .filter(|id| utils::needs_campaign_details(by_id.get(*id)))
            .cloned()
            .collect();
        if !ids.is_empty() {
            let user_id = self.client.validate_info().await?.user_id;
            for chunk in ids.chunks(CHUNK) {
                let queries = utils::campaign_details_queries(chunk, &user_id);
                let res = self
                    .gql_batch(&Value::Array(queries), "DropCampaignDetails")
                    .await?;
                utils::merge_campaign_details(&mut by_id, &res);
            }
        }
        Ok(order.iter().filter_map(|id| by_id.remove(id)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_detail_entry_keeps_the_other_campaigns() {
        let mut by_id: HashMap<String, Value> = HashMap::new();
        by_id.insert("c1".into(), json!({"id": "c1", "name": "Old"}));
        by_id.insert("c2".into(), json!({"id": "c2", "name": "Two"}));
        let answer = super::super::client::split_batch_answer(json!([
            {"data": {"user": {"dropCampaign": {"id": "c1", "name": "New"}}}},
            {"errors": [{"message": "service error"}], "data": null}
        ]))
        .unwrap();
        let merged = utils::merge_campaign_details(&mut by_id, &Value::Array(answer.entries));
        assert_eq!(merged, 1);
        assert_eq!(str_at(&by_id["c1"], &["name"]), Some("New"));
        assert_eq!(str_at(&by_id["c2"], &["name"]), Some("Two"));
    }

    #[test]
    fn directory_channels_skip_drops_disabled_and_nameless() {
        let res = json!({"data": {"game": {"streams": {"edges": [
            {"node": {"id": "s1", "viewersCount": 42, "previewImageURL": "p", "broadcaster": {"id": "1", "login": "a", "displayName": "A", "language": "de", "broadcastSettings": {"title": "T", "isDropsEnabled": true}}}},
            {"node": {"id": "s2", "broadcaster": {"id": "2", "login": "b", "broadcastSettings": {"isDropsEnabled": false}}}},
            {"node": {"id": "s3", "broadcaster": {"id": "3"}}},
            {"node": null}
        ]}}}});
        let ch = parse_directory_channels(&res, "Game");
        assert_eq!(ch.len(), 1);
        assert_eq!(ch[0].id, "1");
        assert_eq!(ch[0].stream_id.as_deref(), Some("s1"));
        assert_eq!(ch[0].display_name, "A");
        assert_eq!(ch[0].viewers, 42);
        assert_eq!(ch[0].game, "Game");
        let v = serde_json::to_value(&ch[0]).unwrap();
        assert_eq!(v["displayName"], "A");
        assert_eq!(v["streamId"], "s1");
    }

    fn live(id: &str, login: &str) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            login: login.into(),
            ..Default::default()
        }
    }

    fn filters(ids: &[&str], logins: &[&str]) -> ChannelFilters {
        ChannelFilters {
            ids: ids.iter().map(|s| s.to_string()).collect(),
            logins: logins.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn allowed_channels_are_asked_for_only_when_the_directory_has_none() {
        let top = vec![live("1", "big"), live("2", "bigger")];
        // Unrestricted campaign: no extra request.
        assert!(allowed_logins_to_look_up(&top, &ChannelFilters::default()).is_empty());
        // An allowed channel is on the page already (by id or by login).
        assert!(allowed_logins_to_look_up(&top, &filters(&["2"], &["small"])).is_empty());
        assert!(allowed_logins_to_look_up(&top, &filters(&[], &["small", " BIG "])).is_empty());
        // None of them is: ask for the allowed logins, each once.
        assert_eq!(
            allowed_logins_to_look_up(&top, &filters(&["9"], &["Small", "small ", "", "tiny"])),
            ["small", "tiny"]
        );
        // Ids alone cannot be asked for.
        assert!(allowed_logins_to_look_up(&top, &filters(&["9"], &[])).is_empty());
        let many: Vec<String> = (0..250).map(|n| format!("c{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let asked = allowed_logins_to_look_up(&[], &filters(&[], &many));
        assert_eq!(asked.len(), MAX_ALLOWED_CHANNEL_LOOKUPS);
        assert_eq!(asked[0], "c0");
    }

    #[test]
    fn stream_info_gives_only_channels_live_with_the_game() {
        let user = |stream: Value, game: Value| {
            json!({"data": {"user": {"id": "7", "login": "small", "displayName": "Small",
                "broadcastSettings": {"title": "Hi", "game": game}, "stream": stream}}})
        };
        let on_air = json!({"id": "s7", "viewersCount": 12});
        let rust = json!({"id": "g", "name": "rust", "displayName": "Rust"});
        let c = parse_stream_info(&user(on_air.clone(), rust.clone()), "Rust").expect("live");
        assert_eq!((c.id.as_str(), c.login.as_str()), ("7", "small"));
        assert_eq!(c.stream_id.as_deref(), Some("s7"));
        assert_eq!(
            (c.viewers, c.title.as_str(), c.game.as_str()),
            (12, "Hi", "Rust")
        );
        assert_eq!(c.display_name, "Small");
        // Offline, another game, no game, an unknown login.
        assert_eq!(parse_stream_info(&user(Value::Null, rust), "Rust"), None);
        let dota = json!({"id": "d", "name": "Dota 2", "displayName": "Dota 2"});
        assert_eq!(parse_stream_info(&user(on_air.clone(), dota), "Rust"), None);
        assert_eq!(parse_stream_info(&user(on_air, Value::Null), "Rust"), None);
        assert_eq!(
            parse_stream_info(&json!({"data": {"user": null}}), "Rust"),
            None
        );
    }

    #[test]
    fn merged_channels_keep_the_list_and_add_new_ones_once() {
        let merged = merge_channels(
            vec![live("1", "big"), live("2", "bigger")],
            vec![live("2", "bigger"), live("7", "small"), live("7", "small")],
        );
        let ids: Vec<&str> = merged.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "7"]);
        assert!(has_allowed_channel(&merged, &filters(&[], &["small"])));
        assert!(!has_allowed_channel(
            &merged[..2],
            &filters(&["7"], &["small"])
        ));
    }

    #[test]
    fn claim_statuses() {
        assert!(is_claim_ok(
            claim_status(&json!({"data": {"claimDropRewards": {"status": "ELIGIBLE_FOR_ALL"}}}))
                .as_deref()
        ));
        assert!(is_claim_ok(
            claim_status(
                &json!({"data": {"claimDropRewards": {"payload": {"status": "ALREADY_CLAIMED"}}}})
            )
            .as_deref()
        ));
        assert!(!is_claim_ok(
            claim_status(
                &json!({"data": {"claimDropRewards": {"error": "DROP_INSTANCE_NOT_FOUND"}}})
            )
            .as_deref()
        ));
        assert!(!is_claim_ok(
            claim_status(&json!({"data": {"claimDropRewards": null}})).as_deref()
        ));
        // Only ELIGIBLE_FOR_ALL is a claim made by this call.
        assert!(!is_already_claimed("ELIGIBLE_FOR_ALL"));
        for status in ["DROP_INSTANCE_ALREADY_CLAIMED", "ALREADY_CLAIMED"] {
            assert!(is_claim_ok(Some(status)) && is_already_claimed(status));
        }
    }

    /// The answer Twitch gave for a finished drop of a campaign whose game account
    /// is not linked. The drop was still unclaimed afterwards.
    #[test]
    fn a_claim_for_an_unlinked_account_claims_nothing() {
        let answer = |status: &str, connected: Value| {
            json!({"data": {"claimDropRewards": {
                "status": status, "isUserAccountConnected": connected,
                "dropType": {"id": "", "campaign": {"id": "", "detailsURL": "", "__typename": "DropCampaign"}, "__typename": "TimeBasedDrop"},
                "__typename": "ClaimDropRewardsPayload"
            }}})
        };
        let unlinked = answer("ELIGIBLE_FOR_ALL", json!(false));
        assert!(is_claim_ok(claim_status(&unlinked).as_deref()));
        assert!(claim_needs_account_link(&unlinked));
        assert!(!claim_needs_account_link(&answer(
            "ELIGIBLE_FOR_ALL",
            json!(true)
        )));
        // Without the field the claim counts, as before.
        assert!(!claim_needs_account_link(
            &json!({"data": {"claimDropRewards": {"status": "ELIGIBLE_FOR_ALL"}}})
        ));
        assert!(!claim_needs_account_link(&answer(
            "DROP_INSTANCE_ALREADY_CLAIMED",
            json!(false)
        )));
    }

    #[test]
    fn drop_progress_parsing() {
        assert_eq!(
            parse_drop_progress(&json!({"data": {"currentUser": {"dropCurrentSession": null}}})),
            None
        );
        assert_eq!(
            parse_drop_progress(
                &json!({"data": {"currentUser": {"dropCurrentSession": {"dropID": ""}}}})
            ),
            None
        );
        let p = parse_drop_progress(&json!({"data": {"currentUser": {"dropCurrentSession": {
            "dropID": " d1 ", "currentMinutesWatched": 12, "requiredMinutesWatched": "60",
            "channel": {"id": 123}, "game": {"displayName": "G"}
        }}}}))
        .unwrap();
        assert_eq!(p.drop_id, "d1");
        assert_eq!(p.current_minutes_watched, 12.0);
        assert_eq!(p.required_minutes_watched, 60.0);
        assert_eq!(p.channel_id.as_deref(), Some("123"));
        assert_eq!(p.game_name.as_deref(), Some("G"));
    }

    #[test]
    fn edge_collector_merges_inventory_and_dashboard() {
        let mut c = EdgeCollector::new(&["ACTIVE", "UPCOMING"]);
        c.add_inventory(&json!({"data": {"currentUser": {"inventory": {
            "dropCampaignsInProgress": [{"id": "c1", "name": "One", "timeBasedDrops": [{"id": "d1", "self": {"currentMinutesWatched": 30}}]}],
            "gameEventDrops": [{"id": " b1 "}, {"id": ""}]
        }}}}));
        let next = c.add_dashboard_page(&json!({"data": {"currentUser": {"dropCampaigns": {
            "edges": [
                {"node": {"id": "c1", "status": "ACTIVE", "game": {"displayName": "G"}}},
                {"node": {"id": "c2", "status": "EXPIRED"}},
                {"node": {"id": "c3", "status": "upcoming"}}
            ],
            "pageInfo": {"hasNextPage": true, "endCursor": "cur"}
        }}}}));
        assert_eq!(next.as_deref(), Some("cur"));
        let done = c.add_dashboard_page(&json!({"data": {"currentUser": {"dropCampaigns": []}}}));
        assert_eq!(done, None);
        let out = c.finish();
        let ids: Vec<&str> = out
            .edges
            .iter()
            .filter_map(|e| str_at(e, &["node", "id"]))
            .collect();
        assert_eq!(ids, vec!["c1", "c3"]);
        assert_eq!(out.edges[0]["node"]["status"], "ACTIVE");
        assert_eq!(
            out.edges[0]["node"]["timeBasedDrops"][0]["self"]["currentMinutesWatched"],
            30
        );
        assert!(out.claimed_benefit_ids.contains_key("b1"));
        assert_eq!(out.claimed_benefit_ids.len(), 1);
    }

    #[test]
    fn inventory_items_claimability_and_hints() {
        let now = parse_iso_ms(Some("2026-12-10T00:00:00Z")).unwrap();
        let campaigns = vec![json!({
            "id": "c1", "name": "Camp", "status": "ACTIVE",
            "startAt": "2026-12-01T00:00:00Z", "endAt": "2026-12-20T00:00:00Z",
            "game": {"displayName": "Game", "boxArtURL": "https://b/{width}x{height}"},
            "self": {"isAccountConnected": true},
            "allow": {"isEnabled": true, "channels": [{"id": "9", "login": "Chan"}]},
            "timeBasedDrops": [
                {"id": "d1", "name": "Done", "requiredMinutesWatched": 60, "self": {"currentMinutesWatched": 60, "dropInstanceID": "inst"}},
                {"id": "d2", "name": "Next", "requiredMinutesWatched": 120, "preconditionDrops": [{"id": "d1"}], "self": {"currentMinutesWatched": 0}},
                {"id": "d3", "name": "Got", "requiredMinutesWatched": 30, "self": {"isClaimed": true}}
            ]
        })];
        let items = build_inventory_items(&campaigns, &utils::ClaimedBenefits::new(), now);
        assert_eq!(items.len(), 3);
        assert!(items[0].is_claimable);
        assert_eq!(items[0].status, InventoryStatus::Progress);
        assert_eq!(
            items[0].allowed_channel_ids,
            Some(vec!["9".to_string()].into())
        );
        assert_eq!(
            items[0].allowed_channel_logins,
            Some(vec!["chan".to_string()].into())
        );
        assert_eq!(
            items[0].campaign_image_url.as_deref(),
            Some("https://b/88x88")
        );
        assert!(items[1].blocked);
        assert_eq!(
            items[1].blocking_reason_hints,
            vec!["missing_prerequisite_drops:d1"]
        );
        assert_eq!(items[2].status, InventoryStatus::Claimed);
        assert_eq!(items[2].earned_minutes, 30.0);
        assert!(!items[2].is_claimable);
        let v = serde_json::to_value(&items[0]).unwrap();
        assert_eq!(v["dropInstanceId"], "inst");
        assert_eq!(v["status"], "progress");
        assert_eq!(v["isClaimable"], true);
    }

    /// Fully watched drops as the Inventory answer has them (`dropCampaignsInProgress`),
    /// one per reward type.
    fn watched_campaign(connected: bool, distribution: &[&str]) -> Value {
        let drops: Vec<Value> = distribution
            .iter()
            .enumerate()
            .map(|(n, distribution)| {
                json!({
                    "id": format!("drop{n}"), "name": "Reward", "requiredMinutesWatched": 90,
                    "startAt": "2026-12-10T07:00:00Z", "endAt": "2027-01-07T06:59:59.999Z",
                    "benefitEdges": [{"benefit": {"id": format!("benefit{n}"), "distributionType": distribution}}],
                    "self": {"hasPreconditionsMet": true, "currentMinutesWatched": 90, "currentSubs": 0,
                        "isClaimed": false, "dropInstanceID": format!("1#camp#drop{n}"), "__typename": "TimeBasedDropSelfEdge"}
                })
            })
            .collect();
        json!({
            "id": "camp", "name": "Camp", "status": "ACTIVE",
            "startAt": "2026-12-10T07:00:00Z", "endAt": "2027-01-07T06:59:59.999Z",
            "accountLinkURL": "https://example.com/twitch-drops",
            "game": {"id": "1", "name": "Game"},
            "self": {"isAccountConnected": connected, "__typename": "DropCampaignSelfEdge"},
            "timeBasedDrops": drops
        })
    }

    #[test]
    fn a_watched_drop_is_claimable_only_with_a_linked_account() {
        let now = parse_iso_ms(Some("2026-12-29T00:00:00Z")).unwrap();
        let items = |campaign: Value| {
            build_inventory_items(&[campaign], &utils::ClaimedBenefits::new(), now)
        };
        let linked = items(watched_campaign(true, &["DIRECT_ENTITLEMENT"]));
        assert!(linked[0].is_claimable);
        // Not linked: the minutes count, but Twitch hands nothing out.
        let unlinked = items(watched_campaign(false, &["DIRECT_ENTITLEMENT", "BADGE"]));
        let reward = &unlinked[0];
        assert!(!reward.is_claimable);
        assert_eq!(reward.status, InventoryStatus::Progress);
        assert_eq!(reward.earned_minutes, 90.0);
        assert!(!reward.blocked);
        assert_eq!(reward.blocking_reason_hints, vec!["account_not_linked"]);
        // A badge or an emote needs no game account; the other drops of its campaign do.
        assert!(unlinked[1].is_claimable && unlinked[1].has_badge_or_emote);
        assert!(reward.campaign_has_badge_or_emote && !reward.has_badge_or_emote);
    }

    /// Prints what Twitch says about the drops the engine would auto-claim, and
    /// about the drops in `DROPPILOT_PROBE_DROPS` (ids, comma separated). Works on
    /// a temp copy of `session.json`; prints no tokens. With
    /// `DROPPILOT_PROBE_CLAIM=1` it sends the claims, prints the raw answers and
    /// reads the drops again.
    /// `DROPPILOT_LEGACY_DIR=%APPDATA%\com.droppilot.app cargo test claim_probe -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn claim_probe() {
        use crate::engine::rules::can_claim_drop;
        use crate::twitch::{client, profile, session};

        let legacy = std::path::PathBuf::from(
            std::env::var("DROPPILOT_LEGACY_DIR").expect("set DROPPILOT_LEGACY_DIR"),
        );
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(
            legacy.join(crate::storage::SESSION_FILE),
            dir.path().join(crate::storage::SESSION_FILE),
        )
        .unwrap();
        let sessions = session::SessionStore::new(dir.path());
        let client = client::TwitchClient::new(sessions, profile::ProfileEnv::from_env());
        println!("revalidate: {:?}", client.revalidate_session().await);
        let service = TwitchService::new(client);
        let wanted: Vec<String> = std::env::var("DROPPILOT_PROBE_DROPS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let send = std::env::var("DROPPILOT_PROBE_CLAIM").as_deref() == Ok("1");

        let mut to_claim: Vec<InventoryItem> = Vec::new();
        for round in ["before", "after"] {
            println!("== {round} the claims ==");
            let inv = service
                .gql(
                    &utils::persisted_query(
                        "Inventory",
                        INVENTORY_HASH,
                        json!({ "fetchRewardCampaigns": true }),
                    ),
                    "Inventory",
                )
                .await
                .unwrap();
            let root = at(&inv, &["data", "currentUser", "inventory"]).unwrap_or(&Value::Null);
            let ids_of = |key: &str| -> Vec<String> {
                arr(root, &[key])
                    .iter()
                    .map(normalize_edge)
                    .filter_map(|e| str_at(&e, &["node", "id"]).map(str::to_string))
                    .collect()
            };
            let in_progress = ids_of("dropCampaignsInProgress");
            println!(
                "inventory: {} campaigns in progress, {} gameEventDrops",
                in_progress.len(),
                arr(root, &["gameEventDrops"]).len()
            );
            let edges = service
                .fetch_campaign_edges(true, &["ACTIVE", "UPCOMING"])
                .await
                .unwrap();
            let detailed = service.enrich_campaigns(&edges.edges).await.unwrap();
            let now = now_ms();
            let items = build_inventory_items(&detailed, &edges.claimed_benefit_ids, now);
            for campaign in &detailed {
                let campaign_id = str_at(campaign, &["id"]).unwrap_or("");
                for drop in arr(campaign, &["timeBasedDrops"]) {
                    let id = str_at(drop, &["id"]).unwrap_or("");
                    let Some(item) = items.iter().find(|i| i.id == id) else {
                        continue;
                    };
                    let claimable = can_claim_drop(item, now, true);
                    if !claimable && !wanted.iter().any(|w| w == id) {
                        continue;
                    }
                    println!("drop {id} \"{}\" ({})", item.title, item.game);
                    println!(
                        "  campaign {campaign_id} status={:?} link={:?} startAt={:?} endAt={:?} self={} source={}",
                        str_at(campaign, &["status"]),
                        str_at(campaign, &["accountLinkURL"]),
                        str_at(campaign, &["startAt"]),
                        str_at(campaign, &["endAt"]),
                        campaign.get("self").unwrap_or(&Value::Null),
                        if in_progress.iter().any(|c| c == campaign_id) {
                            "dropCampaignsInProgress"
                        } else {
                            "dashboard/details"
                        }
                    );
                    println!(
                        "  drop startAt={:?} endAt={:?} required={} preconditions={:?} self={}",
                        str_at(drop, &["startAt"]),
                        str_at(drop, &["endAt"]),
                        utils::pick_required_minutes(drop),
                        utils::precondition_drop_ids(drop),
                        drop.get("self").unwrap_or(&Value::Null)
                    );
                    for benefit in utils::drop_benefits(drop) {
                        let benefit_id = str_at(benefit, &["id"]).unwrap_or("");
                        let awarded = arr(root, &["gameEventDrops"])
                            .iter()
                            .find(|e| trimmed(e, &["id"]) == Some(benefit_id))
                            .map(|e| e.get("lastAwardedAt").cloned().unwrap_or(Value::Null));
                        println!(
                            "  benefit {benefit_id} type={:?} lastAwardedAt={awarded:?}",
                            str_at(benefit, &["distributionType"])
                        );
                    }
                    println!(
                        "  item status={:?} earned={} isClaimable={} hints={:?} claimId={} engineWouldClaim={claimable}",
                        item.status,
                        item.earned_minutes,
                        item.is_claimable,
                        item.blocking_reason_hints,
                        if item.drop_instance_id.is_some() {
                            "dropInstanceID"
                        } else {
                            "fallback user#campaign#drop"
                        }
                    );
                    if claimable && round == "before" {
                        to_claim.push(item.clone());
                    }
                }
            }
            if !send || round == "after" {
                break;
            }
            let user = service.client.validate_info().await.unwrap().user_id;
            for item in &to_claim {
                let claim_id = item.drop_instance_id.clone().unwrap_or_else(|| {
                    format!(
                        "{user}#{}#{}",
                        item.campaign_id.as_deref().unwrap_or(""),
                        item.id
                    )
                });
                let body = utils::persisted_query(
                    "DropsPage_ClaimDropRewards",
                    CLAIM_DROP_REWARDS_HASH,
                    json!({ "input": { "dropInstanceID": claim_id } }),
                );
                let answer = service.gql(&body, "DropsPage_ClaimDropRewards").await;
                println!("claim {} -> {answer:?}", item.id);
            }
        }
    }
}
