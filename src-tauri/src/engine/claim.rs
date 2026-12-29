//! Port of `domain/inventory/inventoryClaimEngine.ts`: auto-claim finished drops
//! with per-drop backoff, and claim from a live `drop-claim` event.
//!
//! The state (`ClaimEngine`) is plain and synchronous. The async drivers lock it
//! only between awaits, so auto-claim, "Claim now" and the event path can overlap
//! like in the TS version without claiming the same drop twice. Callbacks become
//! returned `ClaimEvent`s that the orchestration loop applies.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Mutex;

use serde::Serialize;

use super::rules::{
    can_claim_drop, claim_retry_delay, claim_retry_signature, CLAIM_ATTEMPT_RETRY_MS,
};
use crate::twitch::errors::{codes, TwitchError, TwitchResult};
use crate::twitch::service::{ClaimResult, InventoryItem};

const MAX_FALLBACK_AUTO_CLAIMS_PER_RUN: usize = 1;
const MAX_CLAIM_ERROR_LOGS_PER_RUN: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimRetryState {
    pub attempts: u32,
    pub next_allowed_at: i64,
    pub signature: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaimPayload {
    pub drop_instance_id: Option<String>,
    pub drop_id: Option<String>,
    pub campaign_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaimStatusKind {
    Success,
    Error,
}

/// Same shape as the renderer's `ClaimStatus`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimStatus {
    pub kind: ClaimStatusKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_retry_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClaimEvent {
    /// Report the claim (stats/alert) and mark the drop claimed locally.
    Claimed(Box<InventoryItem>),
    /// Twitch had the drop as claimed before the call: mark it claimed locally and
    /// report nothing. Twitch's inventory can list such a drop as ready on every
    /// start, and it is not a new claim.
    AlreadyClaimed(Box<InventoryItem>),
    Status(ClaimStatus),
    /// The session is gone; the caller logs out / asks to log in again.
    AuthError(String),
    Log {
        warn: bool,
        message: &'static str,
        data: serde_json::Value,
    },
}

/// A live `drop-claim` event, already parsed (see `user_pubsub::parse_event`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DropClaimEvent {
    pub drop_id: Option<String>,
    pub drop_instance_id: Option<String>,
}

pub fn is_auto_claim_candidate(item: &InventoryItem, now: i64) -> bool {
    can_claim_drop(item, now, true)
}

/// Error → (code, message) like `errorInfoFromUnknown` with the claim fallback.
fn error_info(err: &TwitchError) -> (String, String) {
    let code = err.code().unwrap_or(codes::CLAIM_FAILED).to_string();
    let message = err.to_string();
    let message = if message.trim().is_empty() {
        "Drop claim failed".to_string()
    } else {
        message
    };
    (code, message)
}

/// `Ok` with `ok: false` counts as a failure too.
fn check(result: TwitchResult<ClaimResult>) -> TwitchResult<ClaimResult> {
    match result {
        Ok(r) if !r.ok => Err(TwitchError::service(
            codes::CLAIM_FAILED,
            "Drop claim failed",
        )),
        other => other,
    }
}

#[derive(Debug, Default)]
pub struct ClaimEngine {
    attempts_by_id: HashMap<String, i64>,
    retry_by_drop_id: HashMap<String, ClaimRetryState>,
    // Shared by auto-claim, "Claim now" and the event path. A stale snapshot may
    // still list a claimed drop, so without these the same drop would be sent to
    // Twitch again and again.
    in_flight: HashSet<String>,
    claimed: HashSet<String>,
}

impl ClaimEngine {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn try_begin(&mut self, id: &str) -> bool {
        if self.in_flight.contains(id) || self.claimed.contains(id) {
            return false;
        }
        self.in_flight.insert(id.to_string());
        true
    }

    fn finish(&mut self, id: &str, succeeded: bool) {
        self.in_flight.remove(id);
        if succeeded {
            self.claimed.insert(id.to_string());
        }
    }

    pub fn can_attempt_claim(&self, claim_id: &str, now: i64) -> bool {
        let id = claim_id.trim();
        !id.is_empty()
            && now - self.attempts_by_id.get(id).copied().unwrap_or(0) >= CLAIM_ATTEMPT_RETRY_MS
    }

    pub fn mark_claim_attempt(&mut self, claim_id: &str, at: i64) {
        let id = claim_id.trim();
        if !id.is_empty() {
            self.attempts_by_id.insert(id.to_string(), at);
        }
    }

    /// Explicitly claimable drops first, then at most one fallback candidate.
    /// Returns the queue and the number of fallback candidates that were capped.
    pub fn auto_claim_queue(items: &[InventoryItem], now: i64) -> (Vec<InventoryItem>, usize) {
        let candidates: Vec<&InventoryItem> = items
            .iter()
            .filter(|i| is_auto_claim_candidate(i, now))
            .collect();
        let explicit = candidates.iter().filter(|d| d.is_claimable);
        let fallback: Vec<&&InventoryItem> =
            candidates.iter().filter(|d| !d.is_claimable).collect();
        let capped = fallback
            .len()
            .saturating_sub(MAX_FALLBACK_AUTO_CLAIMS_PER_RUN);
        let queue = explicit
            .chain(fallback.into_iter().take(MAX_FALLBACK_AUTO_CLAIMS_PER_RUN))
            .map(|d| (*d).clone())
            .collect();
        (queue, capped)
    }

    /// Backoff check + in-flight guard for one queued auto-claim.
    fn begin_auto(&mut self, drop: &InventoryItem, now: i64) -> bool {
        let signature = claim_retry_signature(drop);
        if self
            .retry_by_drop_id
            .get(&drop.id)
            .is_some_and(|r| r.signature == signature && now < r.next_allowed_at)
        {
            return false;
        }
        if !self.try_begin(&drop.id) {
            return false;
        }
        self.attempts_by_id.insert(drop.id.clone(), now);
        true
    }

    fn succeed_auto(&mut self, drop: &InventoryItem) {
        self.retry_by_drop_id.remove(&drop.id);
        self.attempts_by_id.remove(&drop.id);
    }

    /// Records the failure and returns the attempt count.
    fn fail_auto(&mut self, drop: &InventoryItem, now: i64) -> u32 {
        let signature = claim_retry_signature(drop);
        let attempts = match self.retry_by_drop_id.get(&drop.id) {
            Some(prev) if prev.signature == signature => prev.attempts + 1,
            _ => 1,
        };
        self.retry_by_drop_id.insert(
            drop.id.clone(),
            ClaimRetryState {
                attempts,
                next_allowed_at: now + claim_retry_delay(attempts),
                signature,
            },
        );
        attempts
    }
}

/// Twitch took the claim but handed nothing out (`ClaimResult::needs_account_link`).
/// Nothing was claimed, so nothing is reported. The drop is not marked claimed: once
/// the account is linked the same claim works. Until the drop changes, auto-claim
/// only asks again with the backoff of a failed claim.
/// A badge or an emote is left out: it needs no link, and what Twitch answers for
/// one on an unlinked campaign is not known, so its claim counts as before.
fn needs_account_link_log(title: &str, id: &str) -> ClaimEvent {
    ClaimEvent::Log {
        warn: false,
        message: "inventory: claim needs account link",
        data: serde_json::json!({"title": title, "id": id}),
    }
}

fn lock(engine: &Mutex<ClaimEngine>) -> std::sync::MutexGuard<'_, ClaimEngine> {
    engine.lock().unwrap_or_else(|e| e.into_inner())
}

/// `autoClaimFromInventory`. `now` is the run's clock; `wall_clock` stamps statuses.
pub async fn auto_claim_from_inventory<F, Fut>(
    engine: &Mutex<ClaimEngine>,
    items: &[InventoryItem],
    now: i64,
    wall_clock: impl Fn() -> i64,
    claim: F,
) -> Vec<ClaimEvent>
where
    F: Fn(ClaimPayload) -> Fut,
    Fut: Future<Output = TwitchResult<ClaimResult>>,
{
    let mut events = Vec::new();
    let (queue, capped) = ClaimEngine::auto_claim_queue(items, now);
    if capped > 0 {
        events.push(ClaimEvent::Log {
            warn: false,
            message: "inventory: fallback auto-claim capped",
            data: serde_json::json!({
                "totalFallbackCandidates": capped + MAX_FALLBACK_AUTO_CLAIMS_PER_RUN,
                "processedFallbackCandidates": MAX_FALLBACK_AUTO_CLAIMS_PER_RUN,
            }),
        });
    }
    let mut emitted = 0usize;
    let mut suppressed = 0usize;
    for drop in queue {
        if !lock(engine).begin_auto(&drop, now) {
            continue;
        }
        let result = check(
            claim(ClaimPayload {
                drop_instance_id: drop.drop_instance_id.clone(),
                drop_id: Some(drop.id.clone()),
                campaign_id: drop.campaign_id.clone(),
            })
            .await,
        );
        match result {
            Ok(answer) if answer.needs_account_link && !drop.has_badge_or_emote => {
                {
                    let mut e = lock(engine);
                    e.fail_auto(&drop, now);
                    e.finish(&drop.id, false);
                }
                events.push(needs_account_link_log(&drop.title, &drop.id));
            }
            Ok(answer) => {
                {
                    let mut e = lock(engine);
                    e.succeed_auto(&drop);
                    e.finish(&drop.id, true);
                }
                if answer.already_claimed() {
                    events.push(ClaimEvent::AlreadyClaimed(Box::new(drop.clone())));
                    events.push(ClaimEvent::Log {
                        warn: false,
                        message: "inventory: already claimed",
                        data: serde_json::json!({"title": drop.title, "game": drop.game,
                            "id": drop.id, "status": answer.status}),
                    });
                    continue;
                }
                events.push(ClaimEvent::Claimed(Box::new(drop.clone())));
                events.push(ClaimEvent::Log {
                    warn: false,
                    message: "inventory: auto-claimed",
                    data: serde_json::json!({"title": drop.title, "game": drop.game, "id": drop.id}),
                });
                events.push(ClaimEvent::Status(ClaimStatus {
                    kind: ClaimStatusKind::Success,
                    message: None,
                    code: None,
                    title: Some(drop.title.clone()),
                    at: wall_clock(),
                    next_retry_at: None,
                    attempts: None,
                }));
            }
            Err(TwitchError::Auth { message, .. }) => {
                lock(engine).finish(&drop.id, false);
                events.push(ClaimEvent::Log {
                    warn: true,
                    message: "inventory: claim auth error",
                    data: serde_json::json!({"message": message}),
                });
                events.push(ClaimEvent::AuthError(message));
                return events;
            }
            Err(err) => {
                let attempts = {
                    let mut e = lock(engine);
                    let attempts = e.fail_auto(&drop, now);
                    e.finish(&drop.id, false);
                    attempts
                };
                if emitted < MAX_CLAIM_ERROR_LOGS_PER_RUN {
                    emitted += 1;
                    events.push(ClaimEvent::Log {
                        warn: true,
                        message: "inventory: claim error",
                        data: serde_json::json!({"title": drop.title, "err": err.to_string()}),
                    });
                } else {
                    suppressed += 1;
                }
                let (code, message) = error_info(&err);
                events.push(ClaimEvent::Status(ClaimStatus {
                    kind: ClaimStatusKind::Error,
                    message: Some(message),
                    code: Some(code),
                    title: Some(drop.title.clone()),
                    at: wall_clock(),
                    next_retry_at: Some(now + claim_retry_delay(attempts)),
                    attempts: Some(attempts),
                }));
            }
        }
    }
    if suppressed > 0 {
        events.push(ClaimEvent::Log {
            warn: false,
            message: "inventory: claim errors suppressed",
            data: serde_json::json!({"suppressed": suppressed, "emitted": emitted}),
        });
    }
    events
}

/// `claimFromPubSubDropClaim`. `claimable_item` is the inventory drop the event
/// made claimable, when it is known locally.
pub async fn claim_from_drop_claim_event<F, Fut>(
    engine: &Mutex<ClaimEngine>,
    event: &DropClaimEvent,
    claimable_item: Option<&InventoryItem>,
    now: i64,
    wall_clock: impl Fn() -> i64,
    claim: F,
) -> Vec<ClaimEvent>
where
    F: FnOnce(ClaimPayload) -> Fut,
    Fut: Future<Output = TwitchResult<ClaimResult>>,
{
    let trimmed = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let instance_from_event = trimmed(&event.drop_instance_id);
    let id_from_event = trimmed(&event.drop_id);
    let item_id = claimable_item
        .map(|i| i.id.clone())
        .filter(|s| !s.is_empty());
    let Some(claim_id) = id_from_event
        .clone()
        .or_else(|| item_id.clone())
        .or_else(|| instance_from_event.clone())
    else {
        return vec![];
    };
    {
        let mut e = lock(engine);
        if !e.can_attempt_claim(&claim_id, now) || !e.try_begin(&claim_id) {
            return vec![];
        }
        e.mark_claim_attempt(&claim_id, now);
    }
    let payload = ClaimPayload {
        drop_instance_id: instance_from_event
            .or_else(|| claimable_item.and_then(|i| i.drop_instance_id.clone())),
        drop_id: id_from_event.clone().or(item_id),
        campaign_id: claimable_item.and_then(|i| i.campaign_id.clone()),
    };
    let result = check(claim(payload).await);
    let not_handed_out = result.as_ref().is_ok_and(|r| r.needs_account_link)
        && !claimable_item.is_some_and(|i| i.has_badge_or_emote);
    lock(engine).finish(&claim_id, result.is_ok() && !not_handed_out);
    match result {
        Ok(_) if not_handed_out => vec![needs_account_link_log(
            claimable_item.map_or("", |i| i.title.as_str()),
            &claim_id,
        )],
        Ok(answer) if answer.already_claimed() => claimable_item
            .map(|item| ClaimEvent::AlreadyClaimed(Box::new(item.clone())))
            .into_iter()
            .collect(),
        Ok(_) => claimable_item.map_or_else(Vec::new, |item| {
            vec![
                ClaimEvent::Claimed(Box::new(item.clone())),
                ClaimEvent::Status(ClaimStatus {
                    kind: ClaimStatusKind::Success,
                    message: None,
                    code: None,
                    title: Some(item.title.clone()),
                    at: wall_clock(),
                    next_retry_at: None,
                    attempts: None,
                }),
            ]
        }),
        Err(TwitchError::Auth { message, .. }) => vec![
            ClaimEvent::Log {
                warn: true,
                message: "inventory: claim auth error",
                data: serde_json::json!({"message": message}),
            },
            ClaimEvent::AuthError(message),
        ],
        Err(err) => {
            let (code, message) = error_info(&err);
            vec![ClaimEvent::Status(ClaimStatus {
                kind: ClaimStatusKind::Error,
                message: Some(message),
                code: Some(code),
                title: claimable_item.map(|i| i.title.clone()).or(id_from_event),
                at: wall_clock(),
                next_retry_at: None,
                attempts: None,
            })]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::item as make;
    use serde_json::json;
    use std::cell::Cell;
    use std::rc::Rc;

    fn finished(over: serde_json::Value) -> InventoryItem {
        let mut base = json!({"earnedMinutes": 60});
        crate::engine::rules::test_support::merge(&mut base, over);
        make(base)
    }

    fn answer(status: &str, needs_account_link: bool) -> TwitchResult<ClaimResult> {
        Ok(ClaimResult {
            ok: true,
            status: status.into(),
            claim_id: "x".into(),
            needs_account_link,
        })
    }

    fn ok() -> TwitchResult<ClaimResult> {
        answer("ELIGIBLE_FOR_ALL", false)
    }

    fn already() -> TwitchResult<ClaimResult> {
        answer("DROP_INSTANCE_ALREADY_CLAIMED", false)
    }

    /// Twitch's answer for a campaign whose game account is not linked.
    fn unlinked() -> TwitchResult<ClaimResult> {
        answer("ELIGIBLE_FOR_ALL", true)
    }

    fn fail(msg: &str) -> TwitchResult<ClaimResult> {
        Err(TwitchError::service(codes::CLAIM_FAILED, msg))
    }

    fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
        let c = Rc::new(Cell::new(0));
        (c.clone(), c)
    }

    fn statuses(events: &[ClaimEvent]) -> Vec<&ClaimStatus> {
        events
            .iter()
            .filter_map(|e| match e {
                ClaimEvent::Status(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    fn claimed(events: &[ClaimEvent]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, ClaimEvent::Claimed(_)))
            .count()
    }

    #[test]
    fn auto_claim_candidates_respect_hard_hints() {
        let soft = finished(json!({"isClaimable": false,
            "blockingReasonHints": ["missing_drop_instance_id", "campaign_allow_disabled"]}));
        assert!(is_auto_claim_candidate(&soft, crate::twitch::js::now_ms()));
        let hard = finished(json!({"isClaimable": false,
            "blockingReasonHints": ["inventory_state_mismatch"]}));
        assert!(!is_auto_claim_candidate(&hard, crate::twitch::js::now_ms()));
    }

    #[tokio::test]
    async fn claims_and_reports_success() {
        let engine = Mutex::new(ClaimEngine::default());
        let (calls, seen) = counter();
        let events = auto_claim_from_inventory(
            &engine,
            &[finished(json!({}))],
            1_000,
            || 7,
            |p| {
                seen.set(seen.get() + 1);
                assert_eq!(p.drop_instance_id.as_deref(), Some("inst-1"));
                async { ok() }
            },
        )
        .await;
        assert_eq!(calls.get(), 1);
        assert_eq!(claimed(&events), 1);
        let s = statuses(&events);
        assert_eq!(s[0].kind, ClaimStatusKind::Success);
        assert_eq!(s[0].message, None);
        assert_eq!(s[0].title.as_deref(), Some("Drop 1"));
    }

    #[tokio::test]
    async fn failed_claims_back_off_and_are_not_marked() {
        let engine = Mutex::new(ClaimEngine::default());
        let (calls, seen) = counter();
        let items = [finished(json!({}))];
        let claim = |_| {
            seen.set(seen.get() + 1);
            async { fail("try later") }
        };
        let first = auto_claim_from_inventory(&engine, &items, 2_000, || 0, claim).await;
        let second = auto_claim_from_inventory(&engine, &items, 2_000, || 0, claim).await;
        assert_eq!(calls.get(), 1);
        assert_eq!(claimed(&first), 0);
        assert!(second.is_empty());
        let s = statuses(&first);
        assert_eq!(s[0].kind, ClaimStatusKind::Error);
        assert_eq!(s[0].message.as_deref(), Some("try later"));
        assert_eq!(s[0].attempts, Some(1));
        assert_eq!(s[0].next_retry_at, Some(2_000 + claim_retry_delay(1)));
    }

    /// The engine runs the retry at exactly `next_retry_at` (see `timers.rs`).
    #[tokio::test]
    async fn a_retry_at_the_announced_time_claims() {
        let engine = Mutex::new(ClaimEngine::default());
        let items = [finished(json!({}))];
        let first = auto_claim_from_inventory(
            &engine,
            &items,
            2_000,
            || 0,
            |_| async { fail("try later") },
        )
        .await;
        let retry_at = statuses(&first)[0].next_retry_at.unwrap();
        let early =
            auto_claim_from_inventory(&engine, &items, retry_at - 1, || 0, |_| async { ok() })
                .await;
        assert!(early.is_empty());
        let retried =
            auto_claim_from_inventory(&engine, &items, retry_at, || 0, |_| async { ok() }).await;
        assert_eq!(claimed(&retried), 1);
    }

    #[tokio::test]
    async fn caps_fallback_claims_per_run() {
        let engine = Mutex::new(ClaimEngine::default());
        let items: Vec<InventoryItem> = ["a", "b", "c"]
            .iter()
            .map(|s| {
                make(
                    json!({"id": format!("drop-{s}"), "requiredMinutes": 30, "earnedMinutes": 30,
                    "isClaimable": false, "blockingReasonHints": ["missing_drop_instance_id"],
                    "dropInstanceId": null, "campaignId": format!("camp-{s}")}),
                )
            })
            .collect();
        let (calls, seen) = counter();
        let events = auto_claim_from_inventory(
            &engine,
            &items,
            5_000,
            || 0,
            |_| {
                seen.set(seen.get() + 1);
                async { ok() }
            },
        )
        .await;
        assert_eq!(calls.get(), 1);
        assert!(events.iter().any(|e| matches!(e, ClaimEvent::Log { message, .. } if *message == "inventory: fallback auto-claim capped")));
    }

    #[tokio::test]
    async fn overlapping_runs_claim_once() {
        let engine = Mutex::new(ClaimEngine::default());
        let gate = tokio::sync::Notify::new();
        let (calls, seen) = counter();
        let items = [finished(json!({}))];
        let claim = |_| {
            seen.set(seen.get() + 1);
            async {
                gate.notified().await;
                ok()
            }
        };
        let first = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim);
        let second = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim);
        let event = DropClaimEvent {
            drop_id: Some("drop-1".into()),
            drop_instance_id: Some("inst-1".into()),
        };
        let third =
            claim_from_drop_claim_event(&engine, &event, Some(&items[0]), 1_000, || 0, claim);
        let release = async {
            tokio::task::yield_now().await;
            gate.notify_waiters();
        };
        let (a, b, c, _) = tokio::join!(first, second, third, release);
        assert_eq!(calls.get(), 1);
        assert_eq!(claimed(&a) + claimed(&b) + claimed(&c), 1);
    }

    #[tokio::test]
    async fn claimed_drops_are_not_claimed_again_until_reset() {
        let engine = Mutex::new(ClaimEngine::default());
        let (calls, seen) = counter();
        let items = [finished(json!({}))];
        let claim = |_| {
            seen.set(seen.get() + 1);
            async { ok() }
        };
        let a = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        let b = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert_eq!(calls.get(), 1);
        assert_eq!(claimed(&a) + claimed(&b), 1);
        lock(&engine).reset();
        auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert_eq!(calls.get(), 2);
    }

    /// Twitch can list a claimed drop as ready on every start. Its answer says that
    /// nothing new was claimed: no claim to report, and no second call.
    #[tokio::test]
    async fn an_already_claimed_answer_is_not_a_new_claim() {
        let engine = Mutex::new(ClaimEngine::default());
        let (calls, seen) = counter();
        let items = [finished(json!({}))];
        let claim = |_| {
            seen.set(seen.get() + 1);
            async { already() }
        };
        let first = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert_eq!(claimed(&first), 0);
        assert!(statuses(&first).is_empty());
        assert_eq!(
            first[0],
            ClaimEvent::AlreadyClaimed(Box::new(items[0].clone()))
        );
        let second = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert!(second.is_empty());
        assert_eq!(calls.get(), 1);

        let engine = Mutex::new(ClaimEngine::default());
        let events = claim_from_drop_claim_event(
            &engine,
            &event(),
            Some(&items[0]),
            1_000_000,
            || 0,
            |_| async { already() },
        )
        .await;
        assert_eq!(
            events,
            [ClaimEvent::AlreadyClaimed(Box::new(items[0].clone()))]
        );
    }

    /// Twitch answers a claim for an unlinked game account with success and claims
    /// nothing. That is no claim to report, and the call is not repeated right away.
    /// The drop is not marked claimed: after the link the claim goes through.
    /// (Auto-claim does not send a drop the inventory has as unlinked, so here the
    /// inventory says "linked" and the claim answer disagrees.)
    #[tokio::test]
    async fn a_claim_twitch_did_not_hand_out_is_not_a_claim() {
        let only_a_log = |events: &[ClaimEvent]| {
            matches!(events, [ClaimEvent::Log { message, .. }]
                if *message == "inventory: claim needs account link")
        };
        let engine = Mutex::new(ClaimEngine::default());
        let (calls, seen) = counter();
        let items = [finished(json!({}))];
        let claim = |_| {
            seen.set(seen.get() + 1);
            async { unlinked() }
        };
        let first = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert!(only_a_log(&first), "{first:?}");
        let second = auto_claim_from_inventory(&engine, &items, 1_000, || 0, claim).await;
        assert!(second.is_empty());
        assert_eq!(calls.get(), 1);
        // The account is linked now: the next try is a real claim.
        let retry_at = 1_000 + CLAIM_ATTEMPT_RETRY_MS;
        let third = auto_claim_from_inventory(&engine, &items, retry_at, || 0, |_| async { ok() });
        assert_eq!(claimed(&third.await), 1);

        let engine = Mutex::new(ClaimEngine::default());
        let events = claim_from_drop_claim_event(
            &engine,
            &event(),
            Some(&items[0]),
            1_000_000,
            || 0,
            |_| async { unlinked() },
        )
        .await;
        assert!(only_a_log(&events), "{events:?}");
        let later = auto_claim_from_inventory(&engine, &items, 1_000_000, || 0, |_| async { ok() });
        assert_eq!(claimed(&later.await), 1);

        // A badge or an emote needs no link: its claim counts, as before.
        let engine = Mutex::new(ClaimEngine::default());
        let badge = [finished(json!({"hasBadgeOrEmote": true}))];
        let events =
            auto_claim_from_inventory(&engine, &badge, 1_000, || 0, |_| async { unlinked() });
        assert_eq!(claimed(&events.await), 1);
    }

    fn event() -> DropClaimEvent {
        DropClaimEvent {
            drop_id: Some("drop-1".into()),
            drop_instance_id: Some("inst-1".into()),
        }
    }

    #[tokio::test]
    async fn drop_claim_event_dedupes_failures_within_retry_window() {
        let engine = Mutex::new(ClaimEngine::default());
        let item = finished(json!({}));
        let (calls, seen) = counter();
        let mut now = 1_000_000;
        let mut all = Vec::new();
        for step in [0, CLAIM_ATTEMPT_RETRY_MS - 1, 1] {
            now += step;
            let seen = seen.clone();
            all.extend(
                claim_from_drop_claim_event(
                    &engine,
                    &event(),
                    Some(&item),
                    now,
                    || 0,
                    move |_| {
                        seen.set(seen.get() + 1);
                        async { fail("try later") }
                    },
                )
                .await,
            );
        }
        assert_eq!(calls.get(), 2);
        assert!(
            statuses(&all)
                .iter()
                .all(|s| s.kind == ClaimStatusKind::Error
                    && s.message.as_deref() == Some("try later"))
        );
    }

    #[tokio::test]
    async fn drop_claim_event_reports_only_on_success() {
        let item = finished(json!({}));
        let engine = Mutex::new(ClaimEngine::default());
        let events = claim_from_drop_claim_event(
            &engine,
            &event(),
            Some(&item),
            1_000_000,
            || 0,
            |p| {
                assert_eq!(p.drop_id.as_deref(), Some("drop-1"));
                assert_eq!(p.campaign_id.as_deref(), Some("camp-1"));
                async { ok() }
            },
        )
        .await;
        assert_eq!(events[0], ClaimEvent::Claimed(Box::new(item.clone())));

        let engine = Mutex::new(ClaimEngine::default());
        let events = claim_from_drop_claim_event(
            &engine,
            &event(),
            Some(&item),
            1_000_000,
            || 0,
            |_| async { fail("nope") },
        )
        .await;
        assert_eq!(claimed(&events), 0);
    }

    #[tokio::test]
    async fn drop_claim_event_surfaces_auth_errors() {
        let engine = Mutex::new(ClaimEngine::default());
        let item = finished(json!({}));
        let events = claim_from_drop_claim_event(
            &engine,
            &event(),
            Some(&item),
            1_000_000,
            || 0,
            |_| async {
                Err(TwitchError::Auth {
                    message: "session expired".into(),
                    status: Some(401),
                })
            },
        )
        .await;
        assert!(events.contains(&ClaimEvent::AuthError("session expired".into())));
        assert!(statuses(&events).is_empty());
    }
}
