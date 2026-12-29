//! Port of `domain/inventory/inventoryRules.ts` and `domain/gameName.ts`.

use crate::twitch::js::parse_iso_ms;
use crate::twitch::service::InventoryItem;
use std::collections::BTreeMap;

use crate::twitch::utils::{is_blocking_hint, InventoryStatus};

const CLAIM_RETRY_MAX_MS: i64 = 30 * 60_000;
const CLAIM_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
const SOFT_CLAIM_BLOCKER_REASONS: &[&str] = &[
    "missing_drop_instance_id",
    "account_not_linked",
    "campaign_allow_disabled",
];
pub const CLAIM_ATTEMPT_RETRY_MS: i64 = 90_000;

/// Canonical form for comparing game names from different Twitch APIs and the
/// user's priority list: trimmed and lowercased. Punctuation and numbers stay.
pub fn normalize_game_name(value: &str) -> String {
    value.trim().to_lowercase()
}

/// Tolerant game name equality; false when either side is empty.
pub fn same_game_name(a: &str, b: &str) -> bool {
    let (na, nb) = (normalize_game_name(a), normalize_game_name(b));
    !na.is_empty() && na == nb
}

pub fn is_within_claim_window(item: &InventoryItem, now: i64) -> bool {
    match parse_iso_ms(item.ends_at.as_deref()) {
        None => true,
        Some(end) => now < end + CLAIM_WINDOW_MS,
    }
}

const PREREQUISITE_HINT: &str = "missing_prerequisite_drops:";

pub fn is_hard_watching_blocker_reason(reason: &str) -> bool {
    reason.starts_with(PREREQUISITE_HINT)
        || matches!(
            reason,
            "campaign_not_started"
                | "campaign_expired"
                | "preconditions_not_met"
                | "subscription_required"
        )
}

pub fn has_hard_watching_blockers(item: &InventoryItem) -> bool {
    item.blocking_reason_hints
        .iter()
        .any(|r| is_hard_watching_blocker_reason(r.trim()))
}

pub fn has_hard_claim_blockers(item: &InventoryItem) -> bool {
    item.blocking_reason_hints
        .iter()
        .any(|r| !SOFT_CLAIM_BLOCKER_REASONS.contains(&r.as_str()))
}

fn non_empty(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| !s.is_empty())
}

pub fn has_claim_id_candidate(item: &InventoryItem) -> bool {
    non_empty(&item.drop_instance_id) || (non_empty(&item.campaign_id) && !item.id.is_empty())
}

pub fn required_minutes(item: &InventoryItem) -> f64 {
    if item.required_minutes.is_finite() {
        item.required_minutes.max(0.0)
    } else {
        0.0
    }
}

pub fn earned_minutes(item: &InventoryItem) -> f64 {
    if item.earned_minutes.is_finite() {
        item.earned_minutes.max(0.0)
    } else {
        0.0
    }
}

/// The inventory bucket of a drop (`getCategory` in `shared/utils`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    InProgress,
    Upcoming,
    Finished,
    NotLinked,
    Expired,
    Excluded,
}

/// `getCategory`: `is_linked` is whether the user is logged in (the TS name).
///
/// The only place that decides whether an unlinked campaign counts: a drop whose game
/// account is not linked is `NotLinked` unless one of the two settings allows it.
pub fn get_category(
    item: &InventoryItem,
    is_linked: bool,
    allow_unlinked_badge_emotes: bool,
    allow_unlinked_games: bool,
    now: i64,
) -> Category {
    let allow_unlinked =
        allow_unlinked_games || (allow_unlinked_badge_emotes && item.campaign_has_badge_or_emote);
    if !is_linked || (!item.linked && !allow_unlinked) {
        return Category::NotLinked;
    }
    if item.status == InventoryStatus::Claimed {
        return Category::Finished;
    }
    let expired_status = item.campaign_status.as_deref().unwrap_or("").to_uppercase() == "EXPIRED";
    // `endsAt && endsAt < now`: an unparsable or 0 timestamp does not count.
    let ended = parse_iso_ms(item.ends_at.as_deref()).is_some_and(|e| e != 0 && e < now);
    if expired_status || ended {
        return Category::Expired;
    }
    match item.status {
        InventoryStatus::Progress => Category::InProgress,
        _ => Category::Upcoming,
    }
}

/// Whether watching can still earn minutes toward this drop. `category` is the drop's
/// `get_category`, which has already sorted out unlinked campaigns: a drop that was never
/// watched (`Upcoming`) is as earnable as a started one.
pub fn can_earn_drop(item: &InventoryItem, category: Category) -> bool {
    let required = required_minutes(item);
    if item.status == InventoryStatus::Claimed
        || required <= 0.0
        || earned_minutes(item) >= required
        || item.blocked
        || item.is_claimable
        || has_hard_watching_blockers(item)
    {
        return false;
    }
    matches!(category, Category::InProgress | Category::Upcoming)
}

/// Whether the drop waits for the user to link the game account. Twitch hands a
/// reward out only to a linked account: it answers the claim with `ELIGIBLE_FOR_ALL`
/// and claims nothing, every time. Badges and emotes are Twitch's own and need no link.
pub fn needs_account_link(item: &InventoryItem) -> bool {
    !item.has_badge_or_emote
        && item
            .blocking_reason_hints
            .iter()
            .any(|r| r == "account_not_linked")
}

pub fn can_claim_drop(
    item: &InventoryItem,
    now: i64,
    allow_fallback_when_not_explicit: bool,
) -> bool {
    if item.status == InventoryStatus::Claimed
        || !is_within_claim_window(item, now)
        || !has_claim_id_candidate(item)
        || needs_account_link(item)
    {
        return false;
    }
    let required = required_minutes(item);
    let progress_done = required == 0.0 || earned_minutes(item) >= required;
    if !progress_done {
        return false;
    }
    if item.is_claimable {
        return true;
    }
    // Without required minutes there is nothing to watch for (Twitch hands such drops
    // out for other things), so only Twitch can say that it is ready.
    if !allow_fallback_when_not_explicit || required == 0.0 {
        return false;
    }
    !has_hard_claim_blockers(item)
}

pub fn claim_retry_delay(attempts: u32) -> i64 {
    let exp = attempts.saturating_sub(1).min(20);
    (CLAIM_ATTEMPT_RETRY_MS << exp).min(CLAIM_RETRY_MAX_MS)
}

fn fmt_num(n: f64) -> String {
    let n = if n.is_finite() { n.max(0.0) } else { 0.0 };
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    }
}

pub fn claim_retry_signature(item: &InventoryItem) -> String {
    let status = match item.status {
        InventoryStatus::Locked => "locked",
        InventoryStatus::Progress => "progress",
        InventoryStatus::Claimed => "claimed",
    };
    [
        status.to_string(),
        fmt_num(item.earned_minutes),
        fmt_num(item.required_minutes),
        item.drop_instance_id.clone().unwrap_or_default(),
        item.campaign_id.clone().unwrap_or_default(),
        item.is_claimable.to_string(),
        item.blocking_reason_hints.join("|"),
    ]
    .join("#")
}

/// How long a fully watched, unclaimed prerequisite counts as done (see
/// `unlock_chained_drops`): enough for the claim and the inventory fetch after it.
pub const CHAIN_UNLOCK_HOLD_MS: i64 = 3 * 60_000;

/// All minutes watched, not claimed yet.
pub fn is_fully_watched(item: &InventoryItem) -> bool {
    let required = required_minutes(item);
    item.status != InventoryStatus::Claimed && required > 0.0 && earned_minutes(item) >= required
}

/// Chained drops (drop 2 needs drop 1 claimed) as the engine should see them.
///
/// The `missing_prerequisite_drops` hint comes from the last inventory fetch. When
/// drop 1 completes or is claimed locally (PubSub, progress poll, claim), drop 2
/// keeps that hint until the next fetch, so the game briefly looks like it has
/// nothing to earn and the engine would leave it. This drops the hint where every
/// prerequisite it names is done: claimed, or (with auto-claim) fully watched with
/// its last progress (`progress_at`, the progress anchors) less than
/// `CHAIN_UNLOCK_HOLD_MS` ago. The bound keeps a claim that keeps failing from
/// holding the engine on a game where nothing can be earned.
/// `None` when nothing changes.
pub fn unlock_chained_drops(
    items: &[InventoryItem],
    auto_claim: bool,
    progress_at: &BTreeMap<String, i64>,
    now: i64,
) -> Option<Vec<InventoryItem>> {
    let prerequisite_done = |i: &InventoryItem| {
        i.status == InventoryStatus::Claimed
            || (auto_claim
                && is_fully_watched(i)
                && !has_hard_claim_blockers(i)
                && !needs_account_link(i)
                && progress_at
                    .get(&i.id)
                    .is_some_and(|&at| now - at < CHAIN_UNLOCK_HOLD_MS))
    };
    let done = |id: &str| items.iter().any(|i| i.id == id && prerequisite_done(i));
    let unlocks = |item: &InventoryItem| {
        item.status != InventoryStatus::Claimed
            && item.blocking_reason_hints.iter().any(|h| {
                h.trim()
                    .strip_prefix(PREREQUISITE_HINT)
                    .is_some_and(|ids| ids.split(',').map(str::trim).all(done))
            })
    };
    if !items.iter().any(unlocks) {
        return None;
    }
    Some(
        items
            .iter()
            .map(|item| {
                if !unlocks(item) {
                    return item.clone();
                }
                let mut item = item.clone();
                item.blocking_reason_hints
                    .retain(|h| !h.trim().starts_with(PREREQUISITE_HINT));
                item.blocked = item
                    .blocking_reason_hints
                    .iter()
                    .any(|h| is_blocking_hint(h));
                item
            })
            .collect(),
    )
}

#[cfg(test)]
pub mod test_support {
    use crate::twitch::service::{ChannelInfo, InventoryItem};
    use serde_json::{json, Value};

    /// Builds an item from the same base as the TS tests' `makeItem`, then the overrides.
    pub fn item(overrides: Value) -> InventoryItem {
        let mut base = json!({
            "id": "drop-1", "game": "Game", "title": "Drop 1", "requiredMinutes": 60,
            "earnedMinutes": 10, "status": "progress", "campaignId": "camp-1", "dropInstanceId": "inst-1",
        });
        merge(&mut base, overrides);
        serde_json::from_value(base).expect("valid item")
    }

    /// An item from exactly these fields (everything else default).
    pub fn raw_item(fields: Value) -> InventoryItem {
        serde_json::from_value(fields).expect("valid item")
    }

    pub fn channel(fields: Value) -> ChannelInfo {
        serde_json::from_value(fields).expect("valid channel")
    }

    /// Shallow merge; `null` removes the key (like `undefined` in a TS spread).
    pub fn merge(base: &mut Value, overrides: Value) {
        if let (Some(b), Value::Object(o)) = (base.as_object_mut(), overrides) {
            for (k, v) in o {
                if v.is_null() {
                    b.remove(&k);
                } else {
                    b.insert(k, v);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::item;
    use super::*;
    use serde_json::json;

    use Category::*;

    const NOW: i64 = 1_000_000;

    /// d1's last progress a moment ago.
    fn recent() -> BTreeMap<String, i64> {
        BTreeMap::from([("d1".to_string(), NOW - 1_000)])
    }

    fn chain(first_earned: f64, first_status: &str, hint: &str) -> Vec<InventoryItem> {
        vec![
            item(json!({"id": "d1", "earnedMinutes": first_earned, "status": first_status})),
            item(
                json!({"id": "d2", "earnedMinutes": 0, "status": "locked", "blocked": true, "linked": true,
                "blockingReasonHints": [hint]}),
            ),
        ]
    }

    #[test]
    fn a_finished_prerequisite_unlocks_the_next_drop() {
        let items = chain(60.0, "progress", "missing_prerequisite_drops:d1");
        let unlocked = unlock_chained_drops(&items, true, &recent(), NOW).expect("d2 unlocked");
        assert!(unlocked[1].blocking_reason_hints.is_empty());
        assert!(!unlocked[1].blocked);
        assert_eq!(unlocked[0], items[0]);
        assert!(can_earn_drop(&unlocked[1], Upcoming));
    }

    #[test]
    fn without_auto_claim_only_a_claimed_prerequisite_unlocks() {
        let finished = chain(60.0, "progress", "missing_prerequisite_drops:d1");
        assert_eq!(unlock_chained_drops(&finished, false, &recent(), NOW), None);
        let claimed = chain(60.0, "claimed", "missing_prerequisite_drops:d1");
        assert!(unlock_chained_drops(&claimed, false, &recent(), NOW).is_some());
    }

    #[test]
    fn an_unfinished_or_unknown_prerequisite_keeps_the_lock() {
        assert_eq!(
            unlock_chained_drops(
                &chain(59.0, "progress", "missing_prerequisite_drops:d1"),
                true,
                &recent(),
                NOW
            ),
            None
        );
        // d3 is not in the inventory.
        assert_eq!(
            unlock_chained_drops(
                &chain(60.0, "progress", "missing_prerequisite_drops:d1,d3"),
                true,
                &recent(),
                NOW
            ),
            None
        );
    }

    #[test]
    fn an_unclaimed_prerequisite_counts_only_for_a_while() {
        let items = chain(60.0, "progress", "missing_prerequisite_drops:d1");
        let at = |t: i64| BTreeMap::from([("d1".to_string(), t)]);
        assert!(
            unlock_chained_drops(&items, true, &at(NOW - CHAIN_UNLOCK_HOLD_MS + 1), NOW).is_some()
        );
        assert_eq!(
            unlock_chained_drops(&items, true, &at(NOW - CHAIN_UNLOCK_HOLD_MS), NOW),
            None
        );
        assert_eq!(
            unlock_chained_drops(&items, true, &BTreeMap::new(), NOW),
            None
        );
        // A claimed prerequisite has no time limit.
        let claimed = chain(60.0, "claimed", "missing_prerequisite_drops:d1");
        assert!(unlock_chained_drops(&claimed, true, &BTreeMap::new(), NOW).is_some());
        // A prerequisite that waits for an account link is not about to be claimed.
        let mut unlinked = chain(60.0, "progress", "missing_prerequisite_drops:d1");
        unlinked[0].blocking_reason_hints = vec!["account_not_linked".into()];
        assert_eq!(unlock_chained_drops(&unlinked, true, &recent(), NOW), None);
        unlinked[0].has_badge_or_emote = true;
        assert!(unlock_chained_drops(&unlinked, true, &recent(), NOW).is_some());
    }

    #[test]
    fn other_blockers_stay() {
        let mut items = chain(60.0, "progress", "missing_prerequisite_drops:d1");
        items[1]
            .blocking_reason_hints
            .push("campaign_expired".into());
        let unlocked = unlock_chained_drops(&items, true, &recent(), NOW).unwrap();
        assert_eq!(unlocked[1].blocking_reason_hints, ["campaign_expired"]);
        assert!(unlocked[1].blocked);
    }

    #[test]
    fn game_names() {
        assert!(same_game_name("Marvel Rivals", "  marvel rivals  "));
        assert!(same_game_name("Marvel Rivals", "MARVEL RIVALS"));
        assert!(!same_game_name("Marvel Rivals", "Marvel Rivals 2"));
        assert!(!same_game_name("", ""));
    }

    #[test]
    fn earn_in_progress_and_blocks() {
        assert!(can_earn_drop(&item(json!({})), InProgress));
        assert!(!can_earn_drop(
            &item(json!({"status": "claimed"})),
            InProgress
        ));
        assert!(!can_earn_drop(
            &item(json!({"isClaimable": true})),
            InProgress
        ));
        assert!(!can_earn_drop(
            &item(json!({"requiredMinutes": 0, "earnedMinutes": 0, "status": "locked"})),
            Upcoming
        ));
        for category in [Finished, NotLinked, Expired, Excluded] {
            assert!(!can_earn_drop(&item(json!({})), category));
        }
    }

    fn fresh(overrides: serde_json::Value) -> InventoryItem {
        let mut base = json!({"status": "locked", "earnedMinutes": 0, "dropInstanceId": null, "linked": true, "campaignStatus": "ACTIVE", "blockingReasonHints": []});
        test_support::merge(&mut base, overrides);
        item(base)
    }

    #[test]
    fn a_drop_never_watched_is_earnable_unless_hard_blocked() {
        assert!(can_earn_drop(&fresh(json!({})), Upcoming));
        // The soft hint of an unlinked campaign does not block: the category decides.
        let soft = fresh(json!({"linked": false, "blockingReasonHints": ["account_not_linked"]}));
        assert!(can_earn_drop(&soft, Upcoming));
        assert!(!can_earn_drop(&soft, NotLinked));
        for o in [
            json!({"blocked": true, "blockingReasonHints": ["campaign_not_started"]}),
            json!({"blocked": true, "blockingReasonHints": ["campaign_expired"]}),
            json!({"blocked": true, "blockingReasonHints": ["missing_prerequisite_drops:drop-0"]}),
            json!({"blocked": true, "blockingReasonHints": ["preconditions_not_met"]}),
            json!({"blockingReasonHints": ["campaign_not_started"]}),
            json!({"blockingReasonHints": ["missing_prerequisite_drops:drop-0"]}),
        ] {
            assert!(!can_earn_drop(&fresh(o), Upcoming));
        }
        assert!(!can_earn_drop(
            &item(json!({"blockingReasonHints": ["subscription_required"]})),
            InProgress
        ));
        assert!(!can_earn_drop(
            &fresh(json!({"requiredMinutes": 0})),
            Upcoming
        ));
    }

    /// From the two settings to "is farmed", the way `derive` goes.
    #[test]
    fn unlinked_campaigns_are_farmed_only_with_their_setting() {
        let now = parse_iso_ms(Some("2026-12-16T00:00:00Z")).unwrap();
        let farmed = |item: &InventoryItem, badges: bool, games: bool| {
            can_earn_drop(item, get_category(item, true, badges, games, now))
        };
        let unlinked = json!({"linked": false, "blockingReasonHints": ["account_not_linked"]});
        // Never watched (0 minutes) and already started behave the same.
        for status in [
            json!({}),
            json!({"status": "progress", "earnedMinutes": 10}),
        ] {
            let mut plain = unlinked.clone();
            test_support::merge(&mut plain, status);
            let mut badge = plain.clone();
            test_support::merge(&mut badge, json!({"campaignHasBadgeOrEmote": true}));
            let (plain, badge) = (fresh(plain), fresh(badge));

            assert!(!farmed(&badge, false, false));
            assert!(farmed(&badge, true, false));
            assert!(farmed(&badge, false, true));
            // The badge switch is only for badge and emote campaigns.
            assert!(!farmed(&plain, true, false));
            assert!(farmed(&plain, false, true));
        }
        assert!(farmed(&fresh(json!({})), false, false));
        // A campaign that has not started is never farmed.
        let not_started = fresh(json!({"linked": false, "campaignHasBadgeOrEmote": true,
            "blocked": true, "blockingReasonHints": ["campaign_not_started"]}));
        assert!(!farmed(&not_started, true, true));
        // Signed out: nothing is.
        let signed_out = fresh(json!({}));
        assert!(!can_earn_drop(
            &signed_out,
            get_category(&signed_out, false, true, true, now)
        ));
    }

    #[test]
    fn claim_rules() {
        let now = parse_iso_ms(Some("2026-12-16T00:00:00Z")).unwrap();
        let sub = item(
            json!({"requiredMinutes": 0, "earnedMinutes": 0, "status": "locked", "dropInstanceId": null, "isClaimable": false, "blocked": true, "blockingReasonHints": ["subscription_required"]}),
        );
        assert!(!can_claim_drop(&sub, now, true));
        // "Piñata" drops: nothing to watch, and no blocker that says so
        let event = json!({"requiredMinutes": 0, "earnedMinutes": 0, "status": "locked", "dropInstanceId": null, "isClaimable": false, "blockingReasonHints": ["account_not_linked"]});
        assert!(!can_claim_drop(&item(event), now, true));
        let ready = json!({"requiredMinutes": 0, "earnedMinutes": 0, "isClaimable": true});
        assert!(can_claim_drop(&item(ready), now, true));
        assert!(can_claim_drop(
            &item(json!({"earnedMinutes": 60, "isClaimable": true})),
            now,
            true
        ));
        let soft = item(
            json!({"earnedMinutes": 60, "isClaimable": false, "blockingReasonHints": ["missing_drop_instance_id", "campaign_allow_disabled"]}),
        );
        assert!(can_claim_drop(&soft, now, true));
        // A game account that is not linked: Twitch would claim nothing. Not even a
        // drop that a live event marked as ready is sent.
        for claimable in [false, true] {
            let unlinked = json!({"earnedMinutes": 60, "isClaimable": claimable, "blockingReasonHints": ["account_not_linked"]});
            assert!(!can_claim_drop(&item(unlinked.clone()), now, true));
            let mut badge = unlinked;
            badge["hasBadgeOrEmote"] = json!(true);
            assert!(can_claim_drop(&item(badge), now, true));
        }
        assert!(!can_claim_drop(
            &item(
                json!({"earnedMinutes": 60, "isClaimable": false, "blockingReasonHints": ["inventory_state_mismatch"]})
            ),
            now,
            true
        ));
        assert!(!can_claim_drop(
            &item(json!({"earnedMinutes": 60, "dropInstanceId": null, "campaignId": ""})),
            now,
            true
        ));
        let closed = item(json!({"earnedMinutes": 60, "endsAt": "2026-01-01T00:00:00Z"}));
        assert!(!can_claim_drop(
            &closed,
            parse_iso_ms(Some("2026-01-03T12:00:00Z")).unwrap(),
            true
        ));
    }

    #[test]
    fn categories() {
        let now = parse_iso_ms(Some("2026-12-16T00:00:00Z")).unwrap();
        let linked = item(json!({"linked": true}));
        assert_eq!(get_category(&linked, true, false, false, now), InProgress);
        assert_eq!(get_category(&linked, false, false, false, now), NotLinked);
        let unlinked = item(json!({"linked": false, "campaignHasBadgeOrEmote": true}));
        assert_eq!(get_category(&unlinked, true, false, false, now), NotLinked);
        assert_eq!(get_category(&unlinked, true, true, false, now), InProgress);
        assert_eq!(get_category(&unlinked, true, false, true, now), InProgress);
        assert_eq!(
            get_category(
                &item(json!({"linked": true, "status": "claimed"})),
                true,
                false,
                false,
                now
            ),
            Finished
        );
        assert_eq!(
            get_category(
                &item(json!({"linked": true, "campaignStatus": "expired"})),
                true,
                false,
                false,
                now
            ),
            Expired
        );
        assert_eq!(
            get_category(
                &item(json!({"linked": true, "endsAt": "2026-12-01T00:00:00Z"})),
                true,
                false,
                false,
                now
            ),
            Expired
        );
        assert_eq!(
            get_category(
                &item(json!({"linked": true, "status": "locked"})),
                true,
                false,
                false,
                now
            ),
            Upcoming
        );
    }
}
