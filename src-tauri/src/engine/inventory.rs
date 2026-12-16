//! Ports of `domain/inventory/inventoryPatch.ts`, `inventoryPubSubPatch.ts` and
//! `inventoryPubSubReconciler.ts`: apply live PubSub drop events to the local
//! inventory between full fetches, and schedule the reconciling fetch.
//!
//! `markUpdatedInventoryChange` (UI highlight sets) stays in the renderer.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::twitch::service::InventoryItem;
use crate::twitch::user_pubsub::{EventKind, UserPubSubEvent};
use crate::twitch::utils::InventoryStatus;

/// Same shape as the renderer's `InventoryState`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum InventoryState {
    #[default]
    Idle,
    Loading,
    Ready {
        items: Vec<InventoryItem>,
    },
    Error {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        items: Option<Vec<InventoryItem>>,
    },
}

impl InventoryState {
    /// Items of a ready inventory, or the last items an errored one kept.
    pub fn items(&self) -> Option<&[InventoryItem]> {
        match self {
            Self::Ready { items } => Some(items),
            Self::Error {
                items: Some(items), ..
            } => Some(items),
            _ => None,
        }
    }

    /// Same state with new items (only called for ready/error states).
    fn with_items(&self, items: Vec<InventoryItem>) -> Self {
        match self {
            Self::Error { message, code, .. } => Self::Error {
                message: message.clone(),
                code: code.clone(),
                items: Some(items),
            },
            _ => Self::Ready { items },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InventoryPatch {
    pub changed: bool,
    pub items: Vec<InventoryItem>,
    pub updated_id: Option<String>,
    pub updated_ids: Vec<String>,
    pub delta_minutes: f64,
    pub total_minutes: f64,
    pub claimed_item: Option<InventoryItem>,
    pub claimable_item: Option<InventoryItem>,
}

impl InventoryPatch {
    fn unchanged(items: &[InventoryItem]) -> Self {
        Self {
            changed: false,
            items: items.to_vec(),
            updated_id: None,
            updated_ids: vec![],
            delta_minutes: 0.0,
            total_minutes: total_earned_minutes(items),
            claimed_item: None,
            claimable_item: None,
        }
    }

    fn single(items: Vec<InventoryItem>, index: usize, prev_earned: f64) -> Self {
        let item = items[index].clone();
        Self {
            changed: true,
            updated_id: Some(item.id.clone()),
            updated_ids: vec![item.id.clone()],
            delta_minutes: (item.earned_minutes - prev_earned).max(0.0),
            total_minutes: total_earned_minutes(&items),
            items,
            claimed_item: None,
            claimable_item: None,
        }
    }
}

fn non_neg(n: f64) -> f64 {
    if n.is_finite() {
        n.max(0.0)
    } else {
        0.0
    }
}

fn trimmed(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

pub fn total_earned_minutes(items: &[InventoryItem]) -> f64 {
    items.iter().map(|i| non_neg(i.earned_minutes)).sum()
}

/// A `drop-progress` event raises earned minutes for the drop and for the other
/// in-progress drops of its campaign (Twitch credits them together).
pub fn apply_drop_progress(items: &[InventoryItem], ev: &UserPubSubEvent) -> InventoryPatch {
    if ev.kind != EventKind::DropProgress {
        return InventoryPatch::unchanged(items);
    }
    let progress = ev
        .current_progress_min
        .filter(|n| n.is_finite())
        .map(|n| n.max(0.0));
    let (Some(drop_id), Some(progress)) = (trimmed(ev.drop_id.as_deref()), progress) else {
        return InventoryPatch::unchanged(items);
    };
    let Some(index) = items.iter().position(|i| i.id == drop_id) else {
        return InventoryPatch::unchanged(items);
    };
    let target = &items[index];
    let candidates: Vec<usize> = match trimmed(target.campaign_id.as_deref()) {
        Some(campaign) => items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                trimmed(i.campaign_id.as_deref()) == Some(campaign)
                    && (i.id == target.id || i.status == InventoryStatus::Progress)
            })
            .map(|(idx, _)| idx)
            .collect(),
        None => vec![index],
    };

    let mut next = items.to_vec();
    let mut delta = 0.0;
    let mut updated_id: Option<String> = None;
    let mut updated_ids: Vec<String> = Vec::new();
    for idx in candidates {
        let current = &next[idx];
        let required = non_neg(current.required_minutes);
        let prev = non_neg(current.earned_minutes);
        let raw = prev.max(progress);
        let earned = if required > 0.0 {
            required.min(raw)
        } else {
            raw
        };
        let mut status = current.status;
        if status != InventoryStatus::Claimed
            && ((required > 0.0 && earned >= required)
                || (earned > 0.0 && status == InventoryStatus::Locked))
        {
            status = InventoryStatus::Progress;
        }
        if earned == prev && status == current.status {
            continue;
        }
        delta += (earned - prev).max(0.0);
        if !updated_ids.contains(&current.id) {
            updated_ids.push(current.id.clone());
        }
        if updated_id.is_none() || current.id == target.id {
            updated_id = Some(current.id.clone());
        }
        let item = &mut next[idx];
        item.earned_minutes = earned;
        item.status = status;
    }
    if updated_ids.is_empty() {
        return InventoryPatch::unchanged(items);
    }
    InventoryPatch {
        changed: true,
        total_minutes: total_earned_minutes(&next),
        items: next,
        updated_id,
        updated_ids,
        delta_minutes: delta,
        claimed_item: None,
        claimable_item: None,
    }
}

fn find_drop_claim_target(items: &[InventoryItem], ev: &UserPubSubEvent) -> Option<usize> {
    let drop_id = trimmed(ev.drop_id.as_deref());
    let instance = trimmed(ev.drop_instance_id.as_deref());
    if drop_id.is_none() && instance.is_none() {
        return None;
    }
    items.iter().position(|i| {
        drop_id.is_some_and(|d| i.id == d)
            || instance.is_some_and(|x| i.drop_instance_id.as_deref() == Some(x))
    })
}

/// Twitch's `drop-claim` message means "ready to claim", not "claimed": mark it
/// claimable (full progress, explicit instance id) and leave the status alone.
pub fn apply_drop_claimable(items: &[InventoryItem], ev: &UserPubSubEvent) -> InventoryPatch {
    if ev.kind != EventKind::DropClaim {
        return InventoryPatch::unchanged(items);
    }
    let Some(index) = find_drop_claim_target(items, ev) else {
        return InventoryPatch::unchanged(items);
    };
    let target = &items[index];
    if target.status == InventoryStatus::Claimed {
        return InventoryPatch::unchanged(items);
    }
    let required = non_neg(target.required_minutes);
    let prev = non_neg(target.earned_minutes);
    let earned = required.max(prev);
    let instance = trimmed(ev.drop_instance_id.as_deref())
        .map(str::to_string)
        .or_else(|| target.drop_instance_id.clone());
    if target.status == InventoryStatus::Progress
        && target.is_claimable
        && earned == prev
        && instance == target.drop_instance_id
    {
        return InventoryPatch::unchanged(items);
    }
    let mut next = items.to_vec();
    let item = &mut next[index];
    item.earned_minutes = earned;
    item.status = InventoryStatus::Progress;
    item.is_claimable = true;
    item.drop_instance_id = instance;
    let claimable = item.clone();
    InventoryPatch {
        claimable_item: Some(claimable),
        ..InventoryPatch::single(next, index, prev)
    }
}

/// Marks a drop claimed in local state after a claim call succeeded.
pub fn apply_drop_claimed(
    items: &[InventoryItem],
    drop_id: &str,
    drop_instance_id: Option<&str>,
) -> InventoryPatch {
    let ev = UserPubSubEvent {
        kind: EventKind::DropClaim,
        at: 0,
        topic: "claim-local".into(),
        message_type: "drop-claim".into(),
        drop_id: Some(drop_id.to_string()),
        drop_instance_id: drop_instance_id.map(str::to_string),
        current_progress_min: None,
        required_progress_min: None,
        notification_type: None,
    };
    let Some(index) = find_drop_claim_target(items, &ev) else {
        return InventoryPatch::unchanged(items);
    };
    let target = &items[index];
    let required = non_neg(target.required_minutes);
    let prev = non_neg(target.earned_minutes);
    let earned = if required > 0.0 {
        required.max(prev)
    } else {
        prev
    };
    if target.status == InventoryStatus::Claimed && earned == prev {
        return InventoryPatch::unchanged(items);
    }
    let mut next = items.to_vec();
    next[index].earned_minutes = earned;
    next[index].status = InventoryStatus::Claimed;
    let claimed = next[index].clone();
    InventoryPatch {
        claimed_item: Some(claimed),
        ..InventoryPatch::single(next, index, prev)
    }
}

/// Flips one drop to claimed after a successful claim. `None` = nothing changed.
pub fn mark_drop_claimed(
    inventory: &InventoryState,
    drop: &InventoryItem,
) -> Option<InventoryState> {
    let items = inventory.items().filter(|i| !i.is_empty())?;
    let patch = apply_drop_claimed(items, &drop.id, drop.drop_instance_id.as_deref());
    patch.changed.then(|| inventory.with_items(patch.items))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PubSubPatchResult {
    pub next_inventory: InventoryState,
    pub updated_id: Option<String>,
    pub updated_ids: Vec<String>,
    pub delta_minutes: f64,
    pub next_total_minutes: f64,
    pub claimable_item: Option<InventoryItem>,
}

/// `applyPubSubEventToInventoryState`. `None` = not patched.
pub fn apply_pubsub_event(
    inventory: &InventoryState,
    ev: &UserPubSubEvent,
) -> Option<PubSubPatchResult> {
    let items = inventory.items().filter(|i| !i.is_empty())?;
    let patch = match ev.kind {
        EventKind::DropProgress => apply_drop_progress(items, ev),
        EventKind::DropClaim => apply_drop_claimable(items, ev),
        EventKind::Notification => return None,
    };
    if !patch.changed {
        return None;
    }
    Some(PubSubPatchResult {
        next_inventory: inventory.with_items(patch.items),
        updated_id: patch.updated_id,
        updated_ids: patch.updated_ids,
        delta_minutes: patch.delta_minutes,
        next_total_minutes: patch.total_minutes,
        claimable_item: patch.claimable_item,
    })
}

pub fn patched_anchor_ids(updated_id: Option<&str>, updated_ids: &[String]) -> Vec<String> {
    if !updated_ids.is_empty() {
        updated_ids.to_vec()
    } else {
        updated_id
            .map(|id| vec![id.to_string()])
            .unwrap_or_default()
    }
}

/// Raises each drop's progress anchor to `event_at`. Returns whether it changed.
pub fn merge_progress_anchors(
    anchors: &mut BTreeMap<String, i64>,
    updated_ids: &[String],
    event_at: i64,
) -> bool {
    let mut changed = false;
    for id in updated_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if event_at > anchors.get(id).copied().unwrap_or(0) {
            anchors.insert(id.to_string(), event_at);
            changed = true;
        }
    }
    changed
}

// --- reconciler ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconcilePolicy {
    pub force_loading: bool,
    pub min_gap_ms: i64,
    pub base_delay_ms: i64,
}

/// `InventoryPubSubReconciler` without timers: `schedule` sets a deadline, the
/// loop sleeps until `deadline()` and calls `take_due(now)`.
#[derive(Debug, Default)]
pub struct PubSubReconciler {
    deadline: Option<i64>,
    pending_force: bool,
    last_reconcile_at: i64,
    progress_by_drop_id: HashMap<String, f64>,
}

impl PubSubReconciler {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn clear_scheduled(&mut self) {
        self.deadline = None;
    }

    /// Keeps drop progress monotonic per drop.
    pub fn should_apply_progress(&mut self, drop_id: &str, progress: f64) -> bool {
        let id = drop_id.trim();
        if id.is_empty() || !progress.is_finite() {
            return false;
        }
        let progress = progress.max(0.0);
        if progress <= self.progress_by_drop_id.get(id).copied().unwrap_or(-1.0) {
            return false;
        }
        self.progress_by_drop_id.insert(id.to_string(), progress);
        true
    }

    /// Merges the force flag; a sooner deadline replaces a later one.
    pub fn schedule(&mut self, policy: ReconcilePolicy, now: i64) {
        self.pending_force |= policy.force_loading;
        let next_at = (now + policy.base_delay_ms).max(self.last_reconcile_at + policy.min_gap_ms);
        if self.deadline.is_some_and(|d| next_at >= d) {
            return;
        }
        self.deadline = Some(next_at);
    }

    pub fn deadline(&self) -> Option<i64> {
        self.deadline
    }

    /// When the deadline has passed: clears it and returns the force flag to
    /// reconcile with.
    pub fn take_due(&mut self, now: i64) -> Option<bool> {
        if self.deadline.is_none_or(|d| now < d) {
            return None;
        }
        self.deadline = None;
        self.last_reconcile_at = now;
        Some(std::mem::take(&mut self.pending_force))
    }
}

// --- fetch reconciliation (inventoryFetchState.ts) ----------------------------
// Demo-mode helpers and UI change highlights stay in the renderer.

fn item_key(item: &InventoryItem) -> String {
    let id = item.id.trim();
    match trimmed(item.campaign_id.as_deref()) {
        Some(campaign) => format!("{campaign}::{id}"),
        None => id.to_string(),
    }
}

fn status_rank(s: InventoryStatus) -> u8 {
    match s {
        InventoryStatus::Claimed => 2,
        InventoryStatus::Progress => 1,
        InventoryStatus::Locked => 0,
    }
}

/// A fresh fetch can be older than what live events already told us: never let
/// earned minutes, required minutes or the status go backwards.
pub fn reconcile_fetched_items(
    previous: &[InventoryItem],
    fetched: Vec<InventoryItem>,
) -> Vec<InventoryItem> {
    let mut by_key: HashMap<String, &InventoryItem> = HashMap::new();
    let mut by_id: HashMap<&str, &InventoryItem> = HashMap::new();
    for item in previous {
        let id = item.id.trim();
        if id.is_empty() {
            continue;
        }
        by_key.insert(item_key(item), item);
        by_id.entry(id).or_insert(item);
    }
    fetched
        .into_iter()
        .map(|mut next| {
            let id = next.id.trim();
            if id.is_empty() {
                return next;
            }
            let prev = by_key
                .get(&item_key(&next))
                .or_else(|| by_id.get(id))
                .copied();
            let fetched_required = non_neg(next.required_minutes);
            let required = fetched_required.max(prev.map_or(0.0, |p| non_neg(p.required_minutes)));
            let fetched_earned = non_neg(next.earned_minutes);
            let raw = fetched_earned.max(prev.map_or(0.0, |p| non_neg(p.earned_minutes)));
            let merged = if required > 0.0 {
                required.min(raw)
            } else {
                raw
            };
            let status = match prev {
                Some(p) if status_rank(p.status) >= status_rank(next.status) => p.status,
                _ => next.status,
            };
            let earned = if status == InventoryStatus::Claimed && required > 0.0 {
                merged.max(required)
            } else {
                merged
            };
            if required != fetched_required || earned != fetched_earned || status != next.status {
                next.required_minutes = required;
                next.earned_minutes = earned;
                next.status = status;
            }
            next
        })
        .collect()
}

pub fn elapsed_whole_minutes(from_ms: i64, to_ms: i64) -> i64 {
    ((to_ms - from_ms).max(0)) / 60_000
}

/// New total earned minutes and the growth since the previous total (0 on the first fetch).
pub fn minutes_update(previous_total: Option<f64>, items: &[InventoryItem]) -> (f64, f64) {
    let total = total_earned_minutes(items);
    (total, previous_total.map_or(0.0, |p| (total - p).max(0.0)))
}

/// Drops that are claimed now but were not claimed before.
pub fn newly_claimed_items<'a>(
    previous: &[InventoryItem],
    next: &'a [InventoryItem],
) -> Vec<&'a InventoryItem> {
    let prev: HashMap<&str, InventoryStatus> =
        previous.iter().map(|i| (i.id.as_str(), i.status)).collect();
    next.iter()
        .filter(|i| {
            i.status == InventoryStatus::Claimed
                && prev.get(i.id.as_str()) != Some(&InventoryStatus::Claimed)
        })
        .collect()
}

/// Every drop's progress anchor set to `at` (after a full fetch).
pub fn progress_anchors_for(items: &[InventoryItem], at: i64) -> BTreeMap<String, i64> {
    items
        .iter()
        .map(|i| i.id.trim())
        .filter(|id| !id.is_empty())
        .map(|id| (id.to_string(), at))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rules::test_support::raw_item;
    use serde_json::json;

    fn item(over: serde_json::Value) -> InventoryItem {
        let mut base = json!({"id": "drop-1", "game": "Game", "title": "Drop 1",
            "requiredMinutes": 60, "earnedMinutes": 10, "status": "progress"});
        crate::engine::rules::test_support::merge(&mut base, over);
        raw_item(base)
    }

    fn event(kind: EventKind) -> UserPubSubEvent {
        UserPubSubEvent {
            kind,
            at: 1,
            topic: "user-drop-events.1".into(),
            message_type: "x".into(),
            drop_id: Some("drop-1".into()),
            drop_instance_id: None,
            current_progress_min: None,
            required_progress_min: None,
            notification_type: None,
        }
    }

    #[test]
    fn progress_event_patches_ready_inventory() {
        let inv = InventoryState::Ready {
            items: vec![item(json!({}))],
        };
        let ev = UserPubSubEvent {
            current_progress_min: Some(25.0),
            required_progress_min: Some(60.0),
            ..event(EventKind::DropProgress)
        };
        let r = apply_pubsub_event(&inv, &ev).unwrap();
        assert_eq!(r.delta_minutes, 15.0);
        assert_eq!(r.updated_id.as_deref(), Some("drop-1"));
        assert_eq!(r.next_total_minutes, 25.0);
        let InventoryState::Ready { items } = r.next_inventory else {
            panic!()
        };
        assert_eq!(items[0].earned_minutes, 25.0);
    }

    #[test]
    fn progress_event_credits_the_campaigns_in_progress_drops() {
        let items = vec![
            item(json!({"campaignId": "c"})),
            item(json!({"id": "drop-2", "campaignId": "c", "earnedMinutes": 0})),
            item(
                json!({"id": "drop-3", "campaignId": "c", "status": "locked", "earnedMinutes": 0}),
            ),
            item(json!({"id": "drop-4", "campaignId": "other", "earnedMinutes": 0})),
        ];
        let ev = UserPubSubEvent {
            current_progress_min: Some(70.0),
            ..event(EventKind::DropProgress)
        };
        let p = apply_drop_progress(&items, &ev);
        assert!(p.changed);
        assert_eq!(p.updated_ids, ["drop-1", "drop-2"]);
        assert_eq!(p.items[0].earned_minutes, 60.0); // capped at required
        assert_eq!(p.items[1].earned_minutes, 60.0);
        assert_eq!(p.items[2].earned_minutes, 0.0);
        assert_eq!(p.items[3].earned_minutes, 0.0);
        assert_eq!(p.delta_minutes, 50.0 + 60.0);
        // older progress never lowers earned minutes
        let stale = UserPubSubEvent {
            current_progress_min: Some(5.0),
            ..event(EventKind::DropProgress)
        };
        assert!(!apply_drop_progress(&p.items, &stale).changed);
    }

    #[test]
    fn drop_claim_event_marks_claimable_not_claimed() {
        let inv = InventoryState::Error {
            message: "stale".into(),
            code: Some("x".into()),
            items: Some(vec![item(
                json!({"campaignId": "camp-1", "earnedMinutes": 55, "isClaimable": false}),
            )]),
        };
        let ev = UserPubSubEvent {
            drop_instance_id: Some("inst-1".into()),
            ..event(EventKind::DropClaim)
        };
        let r = apply_pubsub_event(&inv, &ev).unwrap();
        assert_eq!(
            r.claimable_item.as_ref().map(|i| i.id.as_str()),
            Some("drop-1")
        );
        let InventoryState::Error {
            items: Some(items), ..
        } = &r.next_inventory
        else {
            panic!("expected error inventory")
        };
        assert_eq!(items[0].status, InventoryStatus::Progress);
        assert!(items[0].is_claimable);
        assert_eq!(items[0].drop_instance_id.as_deref(), Some("inst-1"));
        assert_eq!(items[0].earned_minutes, 60.0);
    }

    #[test]
    fn unpatchable_events() {
        let claimed = InventoryState::Ready {
            items: vec![item(
                json!({"earnedMinutes": 60, "status": "claimed", "dropInstanceId": "inst-1"}),
            )],
        };
        let ev = UserPubSubEvent {
            drop_instance_id: Some("inst-1".into()),
            ..event(EventKind::DropClaim)
        };
        assert!(apply_pubsub_event(&claimed, &ev).is_none());
        assert!(
            apply_pubsub_event(&InventoryState::Idle, &event(EventKind::Notification)).is_none()
        );
    }

    #[test]
    fn anchors_only_move_forward() {
        let mut anchors = BTreeMap::from([("drop-1".to_string(), 100)]);
        let ids = ["drop-1", " drop-2 ", ""].map(String::from);
        assert!(merge_progress_anchors(&mut anchors, &ids, 90));
        assert_eq!(
            anchors,
            BTreeMap::from([("drop-1".to_string(), 100), ("drop-2".to_string(), 90)])
        );
        assert!(!merge_progress_anchors(
            &mut anchors,
            &["drop-1".into()],
            80
        ));

        let ab = ["a", "b"].map(String::from);
        assert_eq!(patched_anchor_ids(Some("z"), &ab), ab);
        assert_eq!(patched_anchor_ids(Some("z"), &[]), ["z"]);
        assert!(patched_anchor_ids(None, &[]).is_empty());
    }

    #[test]
    fn mark_claimed_after_successful_claim() {
        let inv = InventoryState::Ready {
            items: vec![item(
                json!({"earnedMinutes": 60, "isClaimable": true, "dropInstanceId": "inst-1"}),
            )],
        };
        let next = mark_drop_claimed(&inv, &item(json!({}))).unwrap();
        assert_eq!(next.items().unwrap()[0].status, InventoryStatus::Claimed);
        assert!(mark_drop_claimed(&inv, &item(json!({"id": "other"}))).is_none());
    }

    #[test]
    fn reconciler_progress_is_monotonic() {
        let mut r = PubSubReconciler::default();
        assert!(r.should_apply_progress("drop-1", 5.0));
        assert!(!r.should_apply_progress("drop-1", 5.0));
        assert!(!r.should_apply_progress("drop-1", 4.0));
        assert!(r.should_apply_progress("drop-1", 6.0));
    }

    #[test]
    fn reconciler_merges_force_and_runs_once() {
        let mut r = PubSubReconciler::default();
        let p = |force, gap, delay| ReconcilePolicy {
            force_loading: force,
            min_gap_ms: gap,
            base_delay_ms: delay,
        };
        r.schedule(p(false, 2_000, 500), 1_000);
        r.schedule(p(true, 2_000, 100), 1_100);
        assert_eq!(r.take_due(1_999), None);
        assert_eq!(r.take_due(2_000), Some(true));
        assert_eq!(r.take_due(5_000), None);

        // a sooner reconcile replaces a later one
        let mut r = PubSubReconciler::default();
        r.schedule(p(false, 0, 1_000), 0);
        r.schedule(p(false, 0, 100), 100);
        assert_eq!(r.take_due(200), Some(false));
        assert_eq!(r.take_due(1_000), None);

        // reset clears the deadline and the progress memory
        let mut r = PubSubReconciler::default();
        r.schedule(p(true, 0, 100), 0);
        assert!(r.should_apply_progress("drop-1", 3.0));
        r.reset();
        assert_eq!(r.take_due(200), None);
        assert!(r.should_apply_progress("drop-1", 3.0));
    }

    #[test]
    fn whole_minutes_and_totals() {
        assert_eq!(elapsed_whole_minutes(0, 119_999), 1);
        assert_eq!(elapsed_whole_minutes(10_000, 0), 0);
        let items = vec![
            item(json!({"earnedMinutes": 10})),
            item(json!({"id": "b", "earnedMinutes": 5})),
        ];
        assert_eq!(minutes_update(None, &items), (15.0, 0.0));
        assert_eq!(minutes_update(Some(12.0), &items), (15.0, 3.0));
        assert_eq!(minutes_update(Some(20.0), &items), (15.0, 0.0));
    }

    #[test]
    fn newly_claimed_only() {
        let prev = vec![
            item(json!({"id": "a", "status": "claimed"})),
            item(json!({"id": "b"})),
        ];
        let next = vec![
            item(json!({"id": "a", "status": "claimed"})),
            item(json!({"id": "b", "status": "claimed"})),
            item(json!({"id": "c", "status": "claimed"})),
        ];
        let ids: Vec<&str> = newly_claimed_items(&prev, &next)
            .iter()
            .map(|i| i.id.as_str())
            .collect();
        assert_eq!(ids, ["b", "c"]);
    }

    #[test]
    fn fetch_reconcile_never_goes_backwards() {
        // claimed on first snapshot: earned = required
        let m = reconcile_fetched_items(
            &[],
            vec![item(
                json!({"status": "claimed", "earnedMinutes": 0, "requiredMinutes": 240}),
            )],
        );
        assert_eq!(
            (m[0].status, m[0].required_minutes, m[0].earned_minutes),
            (InventoryStatus::Claimed, 240.0, 240.0)
        );

        let prev = |over| vec![item(merge_into(json!({"campaignId": "camp-1"}), over))];
        // claimed does not regress to an older progress snapshot
        let m = reconcile_fetched_items(
            &prev(json!({"status": "claimed", "earnedMinutes": 240, "requiredMinutes": 240})),
            prev(json!({"earnedMinutes": 0, "requiredMinutes": 240})),
        );
        assert_eq!(
            (m[0].status, m[0].earned_minutes),
            (InventoryStatus::Claimed, 240.0)
        );
        // required minutes survive a snapshot that lost them
        let m = reconcile_fetched_items(
            &prev(json!({"earnedMinutes": 120, "requiredMinutes": 240})),
            prev(json!({"earnedMinutes": 120, "requiredMinutes": 0})),
        );
        assert_eq!((m[0].required_minutes, m[0].earned_minutes), (240.0, 120.0));
        // higher earned minutes survive a stale snapshot
        let m = reconcile_fetched_items(
            &prev(json!({"earnedMinutes": 88, "requiredMinutes": 120})),
            prev(json!({"earnedMinutes": 12, "requiredMinutes": 120})),
        );
        assert_eq!(
            (m[0].status, m[0].earned_minutes),
            (InventoryStatus::Progress, 88.0)
        );
    }

    fn merge_into(mut base: serde_json::Value, over: serde_json::Value) -> serde_json::Value {
        crate::engine::rules::test_support::merge(&mut base, over);
        base
    }

    #[test]
    fn anchors_after_fetch() {
        let items = vec![item(json!({"id": " a "})), item(json!({"id": ""}))];
        assert_eq!(
            progress_anchors_for(&items, 7),
            BTreeMap::from([("a".to_string(), 7)])
        );
    }
}
