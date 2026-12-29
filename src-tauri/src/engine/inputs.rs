//! Step 3 of the engine loop: results of `Io` work and pushed events, applied
//! to the state (the async parts of `useInventory`, `useChannelFetch`,
//! `useChannelLiveDiff` and `useWatchPing`). Call `effects::settle` afterwards.

use serde_json::json;

use super::channels::{
    apply_live_diff, build_channel_diff, channels_after_fetch_failure,
    prioritize_channels_by_allowlist,
};
use super::claim::{ClaimEvent, DropClaimEvent};
use super::effects::{
    channel_retry_delay, request_inventory_fetch, should_track_channels, Io, Notice, Settled,
};
use super::inventory::{
    apply_pubsub_event, mark_drop_claimed, merge_progress_anchors, minutes_update,
    patched_anchor_ids, progress_anchors_for, reconcile_fetched_items, InventoryState,
    ReconcilePolicy,
};
use super::rules::{is_fully_watched, needs_account_link, same_game_name};
use super::state::{derive, EngineState};
use super::timers::schedule_claim_retry;
use super::watch_session::count_watch_ping;
use crate::twitch::errors::{codes, TwitchError};
use crate::twitch::service::{ChannelInfo, DropProgress, InventoryBundle};
use crate::twitch::tracker::DiffEvent;
use crate::twitch::user_pubsub::{EventKind, UserPubSubEvent};

fn auth_message(err: &TwitchError) -> Option<String> {
    match err {
        TwitchError::Auth { message, .. } => Some(message.clone()),
        _ => None,
    }
}

/// Pause after the first failed inventory fetch; it doubles with each failure in a row.
pub const INVENTORY_RETRY_MS: i64 = 2 * 60_000;
/// A `Retry-After` longer than this is not believed.
const RETRY_AFTER_MAX_MS: i64 = 60 * 60_000;

/// The wait Twitch asked for with a 429 (`Retry-After`), within reason; 0 without one.
fn retry_after(err: &TwitchError) -> i64 {
    err.retry_after_ms()
        .unwrap_or(0)
        .clamp(0, RETRY_AFTER_MAX_MS)
}

/// How long to wait after `failures` failed inventory fetches in a row: 2, 4, 8 …
/// minutes, at most `cap_ms` (the normal refresh interval), and never less than
/// the `retry_after_ms` Twitch asked for.
pub fn inventory_retry_delay(failures: u32, retry_after_ms: i64, cap_ms: i64) -> i64 {
    let doublings = failures.saturating_sub(1).min(16);
    let backoff = (INVENTORY_RETRY_MS << doublings).min(cap_ms.max(INVENTORY_RETRY_MS));
    backoff.max(retry_after_ms)
}

/// Fetch shortly after a drop finished: claim availability and unlocks lag a few
/// seconds behind Twitch's events.
const AFTER_DROP_FINISHED: ReconcilePolicy = ReconcilePolicy {
    min_gap_ms: 2_000,
    base_delay_ms: 4_000,
};

/// A finished `Io::FetchInventory`.
pub fn inventory_fetched(
    s: &mut EngineState,
    result: Result<InventoryBundle, TwitchError>,
    now: i64,
    out: &mut Settled,
) {
    s.inventory_fetch_in_flight = false;
    if s.timers.refresh_in_flight {
        s.timers.refresh_in_flight = false;
        s.timers.refresh_next_at = now + s.timers.refresh_delay(&s.settings);
    }
    let prev_items = s.inventory_items().to_vec();
    match result {
        Err(err) => {
            if let Some(message) = auth_message(&err) {
                // The app checks the session. If it is gone, the logout clears the
                // inventory. If it is still good (a stray 401, a token that was just
                // refreshed), the items stay and the retry below fetches again.
                out.log("inventory: auth error", json!({"message": message}));
                out.notices.push(Notice::AuthError(message));
            }
            s.inventory_failures = s.inventory_failures.saturating_add(1);
            let wait = retry_after(&err);
            let cap = super::timers::Timers::refresh_bounds(&s.settings).0;
            let delay = inventory_retry_delay(s.inventory_failures, wait, cap);
            if !err.is_auth() {
                out.log(
                    "inventory: fetch error",
                    json!({"message": err.to_string(), "failures": s.inventory_failures,
                    "retryInSeconds": delay / 1000}),
                );
            }
            s.inventory = InventoryState::Error {
                message: err.to_string(),
                code: err.code().map(str::to_string),
                items: (!prev_items.is_empty()).then_some(prev_items),
            };
            // Nothing is farmed without an inventory, so do not wait for the hourly
            // refresh: started with Windows, the first try often has no network yet.
            // The pause grows while the fetch keeps failing (a rate limit, a query
            // Twitch removed), and a refresh that is due sooner still waits as long
            // as Twitch asked.
            let retry = s.timers.refresh_next_at.min(now + delay);
            s.timers.refresh_next_at = retry.max(now + wait);
        }
        Ok(bundle) => {
            let items = reconcile_fetched_items(&prev_items, bundle.items);
            s.campaigns = bundle.campaigns;
            let (total, delta) = minutes_update(s.inventory_total_minutes, &items);
            out.log(
                "inventory: fetch success",
                json!({"items": items.len(), "totalMinutes": total}),
            );
            if delta > 0.0 {
                out.notices.push(Notice::MinutesEarned(delta));
            }
            s.inventory_total_minutes = Some(total);
            s.progress_anchors = progress_anchors_for(&items, now);
            s.inventory_fetched_at = Some(now);
            s.inventory_failures = 0;
            if s.settings.auto_claim {
                out.io.push(Io::AutoClaim {
                    items: items.clone(),
                });
            }
            s.inventory = InventoryState::Ready { items };
        }
    }
    if std::mem::take(&mut s.inventory_fetch_queued) {
        request_inventory_fetch(s, out);
    }
}

/// A finished `Io::FetchChannels`. Stale answers (other game, older request)
/// are dropped, and stop the tracker when tracking is off by now.
pub fn channels_fetched(
    s: &mut EngineState,
    game: &str,
    request_id: u64,
    result: Result<Vec<ChannelInfo>, TwitchError>,
    now: i64,
    out: &mut Settled,
) {
    s.channels.in_flight.retain(|g| g != game);
    let d = derive(s, now);
    let current = d.display_target_game.clone();
    let finish = |s: &mut EngineState| {
        if game == current {
            s.channels.loading = false;
            s.channels.refreshing = false;
        }
    };
    if game != current || request_id < s.channels.latest_applied_request {
        out.log(
            "channels: ignore stale response",
            json!({"game": game, "current": current, "requestId": request_id}),
        );
        let watching = s.watching.clone();
        let auto_select = s.auto_select_enabled;
        if !should_track_channels(s, &d, watching.as_ref(), auto_select) {
            out.io.push(Io::ClearTracker);
        }
        finish(s);
        return;
    }
    s.channels.latest_applied_request = request_id;
    let prev = s.channels.channels.clone();
    match result {
        Err(err) => {
            if let Some(message) = auth_message(&err) {
                out.notices.push(Notice::AuthError(message));
                s.channels.diff = None;
                s.channels.channels.clear();
                s.channels.error = None;
            } else {
                // Wait before the next try: without a network every try fails at once.
                let c = &mut s.channels;
                c.failures = c.failures.saturating_add(1);
                let delay = channel_retry_delay(c.failures).max(retry_after(&err));
                c.retry_at = Some(now + delay);
                if err.code() == Some(codes::GAME_SLUG_MISSING) {
                    c.permanent_failures = c.permanent_failures.saturating_add(1);
                } else {
                    c.permanent_failures = 0;
                }
                out.log(
                    "channels: fetch error",
                    json!({"message": err.to_string(), "failures": s.channels.failures,
                    "retryInSeconds": delay / 1000}),
                );
                s.channels.error = Some(err.to_string());
                s.channels.diff = None;
                s.channels.channels = channels_after_fetch_failure(&prev, &s.channels.game, game);
            }
        }
        Ok(list) => {
            let list = prioritize_channels_by_allowlist(&list, d.channel_allowlist.as_ref());
            out.log(
                "channels: fetch success",
                json!({"game": game, "count": list.len()}),
            );
            s.channels.diff = build_channel_diff(&prev, &list, now);
            s.channels.channels = list;
            s.channels.fetched_at = Some(now);
            s.channels.game = game.to_string();
            s.channels.failures = 0;
            s.channels.retry_at = None;
            s.channels.permanent_failures = 0;
        }
    }
    finish(s);
}

/// A tracker push (`onChannelsDiff`). The engine loop collects viewer-only diffs
/// before they get here (`runtime.rs`).
pub fn channels_diff_pushed(s: &mut EngineState, diff: &DiffEvent, now: i64) {
    let d = derive(s, now);
    let watching = s.watching.clone();
    let auto_select = s.auto_select_enabled;
    if !s.is_linked()
        || !should_track_channels(s, &d, watching.as_ref(), auto_select)
        || d.display_target_game.is_empty()
        || !same_game_name(&diff.game, &d.display_target_game)
    {
        return;
    }
    let prev = s.channels.channels.clone();
    let next = prioritize_channels_by_allowlist(
        &apply_live_diff(&prev, diff),
        d.channel_allowlist.as_ref(),
    );
    let Some(change) = build_channel_diff(&prev, &next, diff.at) else {
        return;
    };
    s.channels.channels = next;
    s.channels.diff = Some(change);
    s.channels.fetched_at = Some(diff.at);
    s.channels.game = diff.game.clone();
    s.channels.loading = false;
    s.channels.refreshing = false;
}

/// A finished `Io::WatchPing` for the loop `key` it was started for.
pub fn watch_ping_done(
    s: &mut EngineState,
    key: &str,
    result: Result<(), TwitchError>,
    now: i64,
    out: &mut Settled,
) {
    if key != s.timers.ping_key || s.watching.is_none() {
        return; // the loop was restarted or stopped meanwhile
    }
    s.timers.ping_in_flight = false;
    s.timers.ping_next_at = now + s.timers.ping_delay();
    match result {
        Ok(()) => {
            let (credit, next) = count_watch_ping(s.watch_stats.ok_pings_since_credit);
            s.watch_stats.ok_pings_since_credit = next;
            let game = s
                .watching
                .as_ref()
                .map_or(String::new(), |w| w.game.clone());
            if credit && !game.is_empty() {
                out.notices.push(Notice::WatchMinute { game });
            }
            s.watch_stats.last_ok = now;
            s.watch_stats.last_error = None;
            s.watch_stats.next_at = now + super::stall::WATCH_INTERVAL_MS;
        }
        Err(err) => {
            if let Some(message) = auth_message(&err) {
                // The hook forwards the auth error and does not reschedule stats.
                out.notices.push(Notice::AuthError(message));
                return;
            }
            out.log("watch: ping error", json!({"message": err.to_string()}));
            s.watch_stats.last_error = Some(err.to_string());
            s.watch_stats.last_error_code = err.code();
            s.watch_stats.next_at = now + super::stall::WATCH_INTERVAL_MS;
        }
    }
}

fn apply_patch(
    s: &mut EngineState,
    ev: &UserPubSubEvent,
    now: i64,
    out: &mut Settled,
) -> Option<Option<crate::twitch::service::InventoryItem>> {
    let r = apply_pubsub_event(&s.inventory, ev)?;
    s.inventory = r.next_inventory;
    s.inventory_total_minutes = Some(r.next_total_minutes);
    if r.delta_minutes > 0.0 {
        out.notices.push(Notice::MinutesEarned(r.delta_minutes));
    }
    let at = if ev.at > 0 { ev.at } else { now };
    let ids = patched_anchor_ids(r.updated_id.as_deref(), &r.updated_ids);
    merge_progress_anchors(&mut s.progress_anchors, &ids, at);
    Some(r.claimable_item)
}

/// A user PubSub event (drop progress, drop ready to claim, notification).
pub fn user_pubsub_event(s: &mut EngineState, ev: &UserPubSubEvent, now: i64, out: &mut Settled) {
    if !s.is_linked() {
        return;
    }
    match ev.kind {
        EventKind::DropProgress => {
            s.last_progress_update_at = now;
            if let (Some(id), Some(progress)) = (
                ev.drop_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                ev.current_progress_min.filter(|n| n.is_finite()),
            ) {
                if !s.reconciler.should_apply_progress(id, progress.max(0.0)) {
                    return;
                }
            }
            let was_finished = is_finished(s, ev);
            apply_patch(s, ev, now, out);
            reconcile_if_finished(s, ev, was_finished, now);
        }
        EventKind::DropClaim => {
            let Some(claimable) = apply_patch(s, ev, now, out) else {
                return;
            };
            // Twitch would answer the claim as fine and hand nothing out.
            let waits_for_link = claimable.as_ref().is_some_and(needs_account_link);
            if s.settings.auto_claim && !waits_for_link {
                out.io.push(Io::ClaimFromEvent {
                    event: DropClaimEvent {
                        drop_id: ev.drop_id.clone(),
                        drop_instance_id: ev.drop_instance_id.clone(),
                    },
                    item: claimable.map(Box::new),
                });
            }
            s.reconciler.schedule(AFTER_DROP_FINISHED, now);
        }
        // Same delay as a claim: a finished drop sends both, one fetch is enough.
        EventKind::Notification => s.reconciler.schedule(AFTER_DROP_FINISHED, now),
    }
}

/// A finished `Io::DropProgress` (`pollDropProgressOnce`). `None` = no answer
/// or no active session.
pub fn drop_progress_polled(
    s: &mut EngineState,
    channel_id: &str,
    progress: Option<DropProgress>,
    now: i64,
    out: &mut Settled,
) {
    s.timers.poll_in_flight = false;
    let Some(p) = progress else { return };
    s.last_progress_update_at = now;
    // The session can still point at a previously watched channel: ignore it.
    if p.channel_id
        .as_deref()
        .is_some_and(|c| !c.is_empty() && c != channel_id)
    {
        return;
    }
    let id = p.drop_id.trim();
    if id.is_empty() {
        return;
    }
    let current = p.current_minutes_watched.max(0.0);
    if !s.reconciler.should_apply_progress(id, current) {
        return;
    }
    let ev = UserPubSubEvent {
        kind: EventKind::DropProgress,
        at: now,
        topic: "drop-progress-poll".into(),
        message_type: "drop-progress".into(),
        drop_id: Some(id.to_string()),
        drop_instance_id: None,
        current_progress_min: Some(current),
        required_progress_min: Some(p.required_minutes_watched.max(0.0)),
        notification_type: None,
    };
    let was_finished = is_finished(s, &ev);
    apply_patch(s, &ev, now, out);
    reconcile_if_finished(s, &ev, was_finished, now);
}

fn is_finished(s: &EngineState, ev: &UserPubSubEvent) -> bool {
    let Some(id) = ev.drop_id.as_deref().map(str::trim) else {
        return false;
    };
    s.inventory_items()
        .iter()
        .any(|i| i.id == id && is_fully_watched(i))
}

/// A progress update that finished a drop asks for an inventory fetch, like a
/// `drop-claim` event: the fetch makes the drop claimable (and auto-claims it) and
/// unlocks drops chained to it. Without it, a missed `drop-claim` event left the
/// drop waiting for the hourly refresh. Only on the step to 100%, so a drop that
/// stays unclaimed does not fetch again on every update.
fn reconcile_if_finished(s: &mut EngineState, ev: &UserPubSubEvent, was_finished: bool, now: i64) {
    if !was_finished && is_finished(s, ev) {
        s.reconciler.schedule(AFTER_DROP_FINISHED, now);
    }
}

/// Results of `Io::AutoClaim` / `Io::ClaimFromEvent`.
pub fn claim_events(s: &mut EngineState, events: Vec<ClaimEvent>, out: &mut Settled) {
    for event in events {
        match &event {
            ClaimEvent::Claimed(item) | ClaimEvent::AlreadyClaimed(item) => {
                if let Some(next) = mark_drop_claimed(&s.inventory, item) {
                    s.inventory = next;
                }
            }
            ClaimEvent::AuthError(message) => out.notices.push(Notice::AuthError(message.clone())),
            ClaimEvent::Log { message, data, .. } => out.log(message, data.clone()),
            ClaimEvent::Status(status) => {
                if let Some(at) = status.next_retry_at {
                    schedule_claim_retry(s, at);
                }
            }
        }
        // Only a claim made now is told (history, stats, alerts).
        if matches!(event, ClaimEvent::Claimed(_) | ClaimEvent::Status(_)) {
            out.notices.push(Notice::Claim(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::commands::{apply_command, Command};
    use crate::engine::effects::settle;
    use crate::engine::rules::test_support::raw_item;
    use crate::engine::state::{AuthStatus, EngineSettings};
    use crate::twitch::service::InventoryItem;

    fn item(id: &str, game: &str, earned: i64) -> InventoryItem {
        raw_item(
            json!({"id": id, "game": game, "title": id, "requiredMinutes": 60,
            "earnedMinutes": earned, "status": "progress", "linked": true, "campaignId": format!("c-{id}")}),
        )
    }

    fn channel(id: &str, game: &str) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            login: id.into(),
            display_name: id.to_uppercase(),
            game: game.into(),
            ..Default::default()
        }
    }

    fn logged_in() -> EngineState {
        let mut s = EngineState::new(EngineSettings::default());
        s.auth = AuthStatus::Ok;
        s
    }

    fn bundle(items: Vec<InventoryItem>) -> InventoryBundle {
        InventoryBundle {
            items,
            campaigns: vec![],
        }
    }

    /// Runs the engine like the runtime would, answering every Io with fixed data.
    fn run_until_watching(s: &mut EngineState, channels: Vec<ChannelInfo>, now: i64) -> Settled {
        let mut last = Settled::default();
        for _ in 0..6 {
            let out = settle(s, now);
            let mut next = Settled::default();
            for io in &out.io {
                match io {
                    Io::FetchChannels {
                        game, request_id, ..
                    } => {
                        channels_fetched(s, game, *request_id, Ok(channels.clone()), now, &mut next)
                    }
                    Io::FetchInventory => {
                        let items = s.inventory_items().to_vec();
                        inventory_fetched(s, Ok(bundle(items)), now, &mut next)
                    }
                    _ => {}
                }
            }
            last = out;
            if s.watching.is_some() {
                break;
            }
        }
        last
    }

    #[test]
    fn first_fetch_to_watching() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(
            &mut s,
            Ok(bundle(vec![item("a", "A", 10)])),
            1_000,
            &mut out,
        );
        assert!(s.inventory_ready());
        assert!(matches!(out.io[0], Io::AutoClaim { .. }));
        assert!(out.notices.is_empty(), "first fetch credits no minutes");
        let out = run_until_watching(&mut s, vec![channel("x", "A")], 1_000);
        assert_eq!(s.watching.as_ref().unwrap().id, "x");
        // the ping loop and the baseline progress poll start with watching
        assert!(out
            .io
            .iter()
            .any(|io| matches!(io, Io::WatchPing { login, .. } if login == "x")));
        assert!(out
            .io
            .iter()
            .any(|io| matches!(io, Io::DropProgress { .. })));
    }

    #[test]
    fn ping_results_credit_minutes_and_reschedule() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        run_until_watching(&mut s, vec![channel("x", "A")], 0);
        let key = s.timers.ping_key.clone();
        let mut minutes = 0;
        let mut t = 0;
        let mut done_at = 0;
        for _ in 0..6 {
            let mut out = Settled::default();
            watch_ping_done(&mut s, &key, Ok(()), t, &mut out);
            done_at = t;
            minutes += out
                .notices
                .iter()
                .filter(|n| matches!(n, Notice::WatchMinute { .. }))
                .count();
            let delay = s.timers.ping_next_at - t;
            assert!((18_000..=22_000).contains(&delay), "jittered delay {delay}");
            t = s.timers.ping_next_at;
            let out = settle(&mut s, t);
            assert!(out.io.iter().any(|io| matches!(io, Io::WatchPing { .. })));
        }
        assert_eq!(minutes, 2);
        assert_eq!(s.watch_stats.last_ok, done_at);
        // a result for an old loop is ignored
        let mut out = Settled::default();
        watch_ping_done(
            &mut s,
            "old",
            Err(TwitchError::Other("x".into())),
            t,
            &mut out,
        );
        assert!(s.watch_stats.last_error.is_none());
    }

    #[test]
    fn stale_channel_answers_are_dropped() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        settle(&mut s, 0);
        let mut out = Settled::default();
        channels_fetched(
            &mut s,
            "Other",
            1,
            Ok(vec![channel("z", "Other")]),
            0,
            &mut out,
        );
        assert!(s.channels.channels.is_empty());
        assert!(out
            .logs
            .iter()
            .any(|l| l.message == "channels: ignore stale response"));
    }

    #[test]
    fn pubsub_progress_and_claim_flow() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        let progress = UserPubSubEvent {
            kind: EventKind::DropProgress,
            at: 5_000,
            topic: "t".into(),
            message_type: "drop-progress".into(),
            drop_id: Some("a".into()),
            drop_instance_id: None,
            current_progress_min: Some(20.0),
            required_progress_min: Some(60.0),
            notification_type: None,
        };
        let mut out = Settled::default();
        user_pubsub_event(&mut s, &progress, 5_000, &mut out);
        assert_eq!(s.inventory_items()[0].earned_minutes, 20.0);
        assert_eq!(out.notices, [Notice::MinutesEarned(10.0)]);
        assert_eq!(s.progress_anchors["a"], 5_000);
        // the same progress again is ignored
        let mut out = Settled::default();
        user_pubsub_event(&mut s, &progress, 6_000, &mut out);
        assert!(out.notices.is_empty());

        let claim = UserPubSubEvent {
            kind: EventKind::DropClaim,
            drop_instance_id: Some("inst".into()),
            current_progress_min: None,
            ..progress
        };
        let mut out = Settled::default();
        user_pubsub_event(&mut s, &claim, 7_000, &mut out);
        assert!(s.inventory_items()[0].is_claimable);
        assert!(matches!(&out.io[0], Io::ClaimFromEvent { item: Some(i), .. } if i.id == "a"));
        assert_eq!(s.reconciler.deadline(), Some(11_000));
        let out = settle(&mut s, 11_000);
        assert!(out.io.iter().any(|io| matches!(io, Io::FetchInventory)));

        // A drop that waits for an account link: Twitch would hand nothing out, so
        // the event sends no claim. The fetch after it still runs.
        let mut unlinked = logged_in();
        let mut waiting = item("a", "A", 10);
        waiting.blocking_reason_hints = vec!["account_not_linked".into()];
        let mut out = Settled::default();
        inventory_fetched(&mut unlinked, Ok(bundle(vec![waiting])), 0, &mut out);
        let mut out = Settled::default();
        user_pubsub_event(&mut unlinked, &claim, 7_000, &mut out);
        assert!(out.io.is_empty());
        assert!(!unlinked.inventory_items()[0].is_claimable);
        assert_eq!(unlinked.inventory_items()[0].earned_minutes, 60.0);
        assert_eq!(unlinked.reconciler.deadline(), Some(11_000));

        let claimed = s.inventory_items()[0].clone();
        let mut out = Settled::default();
        claim_events(
            &mut s,
            vec![ClaimEvent::Claimed(Box::new(claimed))],
            &mut out,
        );
        assert_eq!(
            s.inventory_items()[0].status,
            crate::twitch::utils::InventoryStatus::Claimed
        );
    }

    #[test]
    fn an_auth_error_with_a_kept_session_keeps_farming_and_retries_soon() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        run_until_watching(&mut s, vec![channel("x", "A")], 0);
        // A refresh a little later gets a 401 from Twitch.
        let at = 30_000;
        let mut out = Settled::default();
        apply_command(&mut s, Command::RefreshInventory, at, &mut out);
        assert!(out.io.contains(&Io::FetchInventory));
        let mut out = Settled::default();
        inventory_fetched(&mut s, Err(TwitchError::unauthorized()), at, &mut out);
        assert_eq!(out.notices, [Notice::AuthError("Unauthorized".into())]);
        // The session check keeps the login (no `SetAuth`): the drops and the
        // stream stay, and the next fetch comes after the retry pause.
        settle(&mut s, at);
        assert_eq!(s.inventory_items().len(), 1);
        assert_eq!(s.watching.as_ref().unwrap().id, "x");
        let before = settle(&mut s, at + INVENTORY_RETRY_MS - 1);
        assert!(!before.io.contains(&Io::FetchInventory));
        let retry = settle(&mut s, at + INVENTORY_RETRY_MS);
        assert!(retry.io.contains(&Io::FetchInventory));
    }

    const MINUTE: i64 = 60_000;

    fn rate_limited(retry_after_seconds: Option<i64>) -> TwitchError {
        TwitchError::RateLimited {
            message: "Twitch GQL error 429".into(),
            retry_after_ms: retry_after_seconds.map(|s| s * 1000),
        }
    }

    #[test]
    fn the_inventory_retry_pause_doubles_up_to_the_refresh_interval() {
        let hour = 60 * MINUTE;
        let delays: Vec<i64> = (1..=7)
            .map(|n| inventory_retry_delay(n, 0, hour) / MINUTE)
            .collect();
        assert_eq!(delays, [2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(inventory_retry_delay(u32::MAX, 0, hour), hour);
        // Twitch asked for more than the pause: wait as long as it said.
        assert_eq!(inventory_retry_delay(1, 5 * MINUTE, hour), 5 * MINUTE);
        assert_eq!(inventory_retry_delay(3, 5 * MINUTE, hour), 8 * MINUTE);
        assert!(inventory_retry_delay(1, retry_after(&rate_limited(Some(120))), hour) >= 120_000);
        // An absurd header is cut to an hour.
        assert_eq!(retry_after(&rate_limited(Some(999_999))), 60 * MINUTE);
        assert_eq!(retry_after(&rate_limited(None)), 0);
    }

    /// Answers the inventory fetch the engine asks for at `now` with an error.
    /// Returns the pause until the next fetch, `None` if it did not ask.
    fn fail_inventory_fetch(s: &mut EngineState, now: i64, err: TwitchError) -> Option<i64> {
        if !settle(s, now).io.contains(&Io::FetchInventory) {
            return None;
        }
        inventory_fetched(s, Err(err), now, &mut Settled::default());
        settle(s, now);
        Some(s.timers.refresh_next_at - now)
    }

    #[test]
    fn failing_inventory_fetches_are_retried_with_a_growing_pause() {
        let mut s = logged_in();
        let mut out = Settled::default();
        apply_command(&mut s, Command::SetAuth(AuthStatus::Unknown), 0, &mut out);
        apply_command(&mut s, Command::SetAuth(AuthStatus::Ok), 0, &mut out);
        assert!(out.io.contains(&Io::FetchInventory));
        settle(&mut s, 0);
        let offline = || TwitchError::Other("no network".into());
        inventory_fetched(&mut s, Err(offline()), 0, &mut out);
        settle(&mut s, 0);
        let mut pauses = vec![s.timers.refresh_next_at];
        for _ in 0..2 {
            let now = s.timers.refresh_next_at;
            // Nothing is sent before the pause is over.
            assert!(!settle(&mut s, now - 1).io.contains(&Io::FetchInventory));
            pauses.push(fail_inventory_fetch(&mut s, now, offline()).expect("retry"));
        }
        assert_eq!(pauses, [2 * MINUTE, 4 * MINUTE, 8 * MINUTE]);
        assert_eq!(s.inventory_failures, 3);

        // A good answer ends it: the next failure starts at 2 minutes again.
        let now = s.timers.refresh_next_at;
        assert!(settle(&mut s, now).io.contains(&Io::FetchInventory));
        inventory_fetched(&mut s, Ok(bundle(vec![])), now, &mut out);
        assert_eq!(s.inventory_failures, 0);
        let now = s.timers.refresh_next_at;
        assert_eq!(
            fail_inventory_fetch(&mut s, now, offline()),
            Some(2 * MINUTE)
        );
    }

    #[test]
    fn a_rate_limit_waits_as_long_as_twitch_asked() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        run_until_watching(&mut s, vec![channel("x", "A")], 0);
        // The hourly refresh is due in a minute when a refresh the user asked for
        // gets a 429 with `Retry-After: 300`.
        let now = s.timers.refresh_next_at - MINUTE;
        apply_command(&mut s, Command::RefreshInventory, now, &mut out);
        inventory_fetched(&mut s, Err(rate_limited(Some(300))), now, &mut out);
        assert_eq!(s.timers.refresh_next_at, now + 5 * MINUTE);
        assert!(matches!(
            &s.inventory,
            InventoryState::Error { code: Some(code), .. } if code == codes::GQL_FAILED
        ));
        // Until then the engine's own probes stay quiet, even when a drop is overdue.
        for t in (0..5 * MINUTE).step_by(20_000) {
            let out = settle(&mut s, now + t);
            assert!(!out.io.contains(&Io::FetchInventory), "fetch after {t} ms");
        }
        assert!(settle(&mut s, now + 5 * MINUTE)
            .io
            .contains(&Io::FetchInventory));

        // The channel list waits for it as well.
        let mut s = logged_in();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        let fetch = settle(&mut s, 0);
        let request_id = fetch
            .io
            .iter()
            .find_map(|io| match io {
                Io::FetchChannels { request_id, .. } => Some(*request_id),
                _ => None,
            })
            .expect("channel fetch");
        let limited = Err(rate_limited(Some(120)));
        channels_fetched(&mut s, "A", request_id, limited, 0, &mut out);
        assert_eq!(s.channels.retry_at, Some(120_000));
    }

    #[test]
    fn an_auth_error_on_the_first_fetch_retries_soon() {
        let mut s = logged_in();
        let mut out = Settled::default();
        apply_command(&mut s, Command::SetAuth(AuthStatus::Unknown), 0, &mut out);
        apply_command(&mut s, Command::SetAuth(AuthStatus::Ok), 0, &mut out);
        assert!(out.io.contains(&Io::FetchInventory));
        settle(&mut s, 0);
        inventory_fetched(&mut s, Err(TwitchError::unauthorized()), 1, &mut out);
        assert!(matches!(
            s.inventory,
            InventoryState::Error { items: None, .. }
        ));
        settle(&mut s, 1);
        assert!(settle(&mut s, 1 + INVENTORY_RETRY_MS)
            .io
            .contains(&Io::FetchInventory));
    }

    #[test]
    fn a_logout_after_an_auth_error_clears_the_inventory() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(vec![item("a", "A", 10)])), 0, &mut out);
        inventory_fetched(&mut s, Err(TwitchError::unauthorized()), 1, &mut out);
        apply_command(&mut s, Command::SetAuth(AuthStatus::Unknown), 2, &mut out);
        assert_eq!(s.inventory, InventoryState::Idle);
    }

    /// Game A: a chained campaign (a1 almost done, a2 needs a1 claimed). Game B
    /// ranks below it. Returns the state watching A.
    fn watching_chain(auto_claim: bool) -> EngineState {
        let mut s = EngineState::new(EngineSettings {
            priority_games: vec!["A".into(), "B".into()],
            auto_claim,
            ..EngineSettings::default()
        });
        s.auth = AuthStatus::Ok;
        let chained = |id: &str, earned: i64, extra: serde_json::Value| {
            let mut v = json!({"id": id, "game": "A", "title": id, "requiredMinutes": 60,
                "earnedMinutes": earned, "status": if earned > 0 { "progress" } else { "locked" },
                "linked": true, "campaignId": "c-a", "dropInstanceId": format!("inst-{id}")});
            crate::engine::rules::test_support::merge(&mut v, extra);
            raw_item(v)
        };
        let items = vec![
            chained("a1", 50, json!({})),
            chained(
                "a2",
                0,
                json!({"blocked": true, "blockingReasonHints": ["missing_prerequisite_drops:a1"]}),
            ),
            item("b1", "B", 0),
        ];
        let mut out = Settled::default();
        inventory_fetched(&mut s, Ok(bundle(items)), 1_000, &mut out);
        run_until_watching(&mut s, vec![channel("x", "A")], 1_000);
        assert_eq!(s.watching.as_ref().map(|w| w.game.as_str()), Some("A"));
        s
    }

    fn finish_a1(s: &mut EngineState, now: i64) -> Settled {
        let ev = UserPubSubEvent {
            kind: EventKind::DropProgress,
            at: now,
            topic: "t".into(),
            message_type: "drop-progress".into(),
            drop_id: Some("a1".into()),
            drop_instance_id: None,
            current_progress_min: Some(60.0),
            required_progress_min: Some(60.0),
            notification_type: None,
        };
        let mut out = Settled::default();
        user_pubsub_event(s, &ev, now, &mut out);
        settle(s, now)
    }

    #[test]
    fn a_finished_chained_drop_keeps_its_game() {
        let mut s = watching_chain(true);
        finish_a1(&mut s, 2_000);
        assert_eq!(s.active_target_game, "A");
        assert_eq!(s.watching.as_ref().map(|w| w.id.as_str()), Some("x"));
        // The drop is claimed locally before the next fetch: still A.
        let a1 = s.inventory_items()[0].clone();
        let mut out = Settled::default();
        claim_events(&mut s, vec![ClaimEvent::Claimed(Box::new(a1))], &mut out);
        settle(&mut s, 3_000);
        assert_eq!(s.active_target_game, "A");
        assert_eq!(s.watching.as_ref().map(|w| w.id.as_str()), Some("x"));
    }

    #[test]
    fn a_drop_twitch_had_claimed_before_is_marked_but_not_told() {
        let mut s = watching_chain(true);
        let a1 = s.inventory_items()[0].clone();
        let mut out = Settled::default();
        claim_events(
            &mut s,
            vec![ClaimEvent::AlreadyClaimed(Box::new(a1.clone()))],
            &mut out,
        );
        assert_eq!(
            s.inventory_items()[0].status,
            crate::twitch::utils::InventoryStatus::Claimed
        );
        assert!(out.notices.is_empty());
        // A claim made now is told.
        claim_events(&mut s, vec![ClaimEvent::Claimed(Box::new(a1))], &mut out);
        assert!(matches!(
            out.notices[..],
            [Notice::Claim(ClaimEvent::Claimed(_))]
        ));
    }

    #[test]
    fn a_finished_drop_that_is_never_claimed_lets_the_game_go() {
        let mut s = watching_chain(true);
        finish_a1(&mut s, 2_000);
        assert_eq!(s.active_target_game, "A");
        // The claim keeps failing: after the hold the chain counts as locked again.
        settle(&mut s, 2_000 + crate::engine::rules::CHAIN_UNLOCK_HOLD_MS);
        assert_eq!(s.active_target_game, "B");
    }

    #[test]
    fn without_auto_claim_a_finished_chain_moves_on() {
        let mut s = watching_chain(false);
        finish_a1(&mut s, 2_000);
        assert_eq!(s.active_target_game, "B");
    }

    #[test]
    fn a_progress_poll_that_finishes_a_drop_asks_for_a_fetch() {
        let mut s = watching_chain(true);
        let mut out = Settled::default();
        let poll = DropProgress {
            drop_id: "a1".into(),
            current_minutes_watched: 60.0,
            required_minutes_watched: 60.0,
            channel_id: None,
            game_name: None,
        };
        drop_progress_polled(&mut s, "x", Some(poll), 2_000, &mut out);
        assert_eq!(s.reconciler.deadline(), Some(6_000));
    }

    #[test]
    fn progress_short_of_the_end_asks_for_no_fetch() {
        let mut s = watching_chain(true);
        let mut out = Settled::default();
        let poll = DropProgress {
            drop_id: "a1".into(),
            current_minutes_watched: 55.0,
            required_minutes_watched: 60.0,
            channel_id: None,
            game_name: None,
        };
        drop_progress_polled(&mut s, "x", Some(poll), 2_000, &mut out);
        assert_eq!(s.reconciler.deadline(), None);
    }

    /// Answers every Io like the runtime would, with the live channels of each game
    /// (channel lists 100 ms after the request).
    fn run_with_live(s: &mut EngineState, live: &[ChannelInfo], now: i64) {
        for _ in 0..6 {
            let out = settle(s, now);
            let mut next = Settled::default();
            for io in &out.io {
                match io {
                    Io::FetchChannels {
                        game, request_id, ..
                    } => {
                        let of_game = live.iter().filter(|c| &c.game == game).cloned().collect();
                        // The answer arrives a moment after the request.
                        channels_fetched(s, game, *request_id, Ok(of_game), now + 100, &mut next)
                    }
                    Io::FetchInventory => {
                        let items = s.inventory_items().to_vec();
                        inventory_fetched(s, Ok(bundle(items)), now, &mut next)
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn a_top_game_without_live_channels_does_not_block_farming() {
        let mut s = EngineState::new(EngineSettings {
            priority_games: vec!["A".into(), "B".into()],
            ..EngineSettings::default()
        });
        s.auth = AuthStatus::Ok;
        let mut out = Settled::default();
        let items = vec![item("a", "A", 10), item("b", "B", 10)];
        inventory_fetched(&mut s, Ok(bundle(items)), 1_000, &mut out);
        let live = [channel("y", "B")];
        run_with_live(&mut s, &live, 1_000);
        assert_eq!(s.active_target_game, "A");
        assert!(s.watching.is_none(), "nobody streams A");
        // The empty list holds through the grace: move on to B and watch it.
        let later = 1_000 + crate::engine::stall::NO_FARMABLE_DROP_GRACE_MS;
        run_with_live(&mut s, &live, later);
        assert_eq!(s.active_target_game, "B");
        assert_eq!(s.watching.as_ref().map(|w| w.id.as_str()), Some("y"));
    }

    #[test]
    fn a_single_game_without_live_channels_keeps_waiting() {
        let mut s = logged_in();
        let mut out = Settled::default();
        inventory_fetched(
            &mut s,
            Ok(bundle(vec![item("a", "A", 10)])),
            1_000,
            &mut out,
        );
        run_with_live(&mut s, &[], 1_000);
        run_with_live(&mut s, &[], 1_000 + 10 * 60_000);
        assert_eq!(s.active_target_game, "A");
        assert!(s.cooldowns.is_empty());
    }

    fn claim_failed(retry_at: i64) -> Vec<ClaimEvent> {
        use crate::engine::claim::{ClaimStatus, ClaimStatusKind};
        vec![ClaimEvent::Status(ClaimStatus {
            kind: ClaimStatusKind::Error,
            message: Some("boom".into()),
            code: Some("x".into()),
            title: Some("a".into()),
            at: 0,
            next_retry_at: Some(retry_at),
            attempts: Some(1),
        })]
    }

    fn auto_claims(out: &Settled) -> usize {
        out.io
            .iter()
            .filter(|io| matches!(io, Io::AutoClaim { .. }))
            .count()
    }

    fn ready(settings: EngineSettings) -> EngineState {
        let mut s = EngineState::new(settings);
        s.auth = AuthStatus::Ok;
        let mut out = Settled::default();
        inventory_fetched(
            &mut s,
            Ok(bundle(vec![item("a", "A", 60)])),
            1_000,
            &mut out,
        );
        s
    }

    #[test]
    fn failed_claim_runs_again_when_its_backoff_ends() {
        let mut s = ready(EngineSettings::default());
        settle(&mut s, 1_000);
        let mut out = Settled::default();
        claim_events(&mut s, claim_failed(91_000), &mut out);
        let d = derive(&s, 2_000);
        assert_eq!(
            crate::engine::timers::next_wake(&s, &d, 2_000),
            Some(91_000)
        );
        assert_eq!(
            auto_claims(&settle(&mut s, 90_999)),
            0,
            "not before the backoff ends"
        );
        assert_eq!(auto_claims(&settle(&mut s, 91_000)), 1);
        assert_eq!(
            auto_claims(&settle(&mut s, 91_001)),
            0,
            "one retry per failure"
        );
        assert!(s.timers.claim_retries.is_empty());
    }

    #[test]
    fn every_failed_claim_gets_its_retry() {
        let mut s = ready(EngineSettings::default());
        let mut out = Settled::default();
        claim_events(&mut s, claim_failed(300_000), &mut out);
        claim_events(&mut s, claim_failed(91_000), &mut out);
        claim_events(&mut s, claim_failed(200_000), &mut out);
        assert_eq!(s.timers.claim_retries, [91_000, 200_000, 300_000]);
        assert_eq!(auto_claims(&settle(&mut s, 91_000)), 1);
        // The later drops keep their times after the first retry ran.
        let d = derive(&s, 91_000);
        assert_eq!(
            crate::engine::timers::next_wake(&s, &d, 91_000),
            Some(200_000)
        );
        assert_eq!(auto_claims(&settle(&mut s, 200_000)), 1);
        assert_eq!(auto_claims(&settle(&mut s, 300_000)), 1);
    }

    #[test]
    fn no_claim_retry_with_auto_claim_off() {
        let mut s = ready(EngineSettings {
            auto_claim: false,
            ..EngineSettings::default()
        });
        let mut out = Settled::default();
        claim_events(&mut s, claim_failed(91_000), &mut out);
        assert_eq!(auto_claims(&settle(&mut s, 91_000)), 0);
        assert!(s.timers.claim_retries.is_empty());
    }
}
