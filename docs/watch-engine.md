# Watch Engine

How DropPilot decides **what to watch, when to switch, and when to give up** on a
game. Two pieces work together:

- **Suppression reducer** — `src-tauri/src/engine/watch_engine.rs`. A pure
  state machine that prevents the auto-watcher from immediately re-picking a game the
  user just stopped or that just stalled.
- **Stall recovery** — pure decision functions in `stall.rs`
  (`decide_idle_no_farmable`, `decide_watching_no_farmable`, `decide_no_progress_recovery`)
  executed by `effects.rs`. Detects "no watch-time progress" and decides
  whether to switch channels or retarget to the next priority game.

Both run inside the engine task (`runtime.rs`), which owns the state: after every input
`effects::settle` runs the effects until nothing changes any more. Demo mode runs no
engine; it shows sample data (`src/renderer/shared/platform/demoEngine.ts`).

For the end-to-end runtime sequence (priority → channels → ping → stall), see
[`watch-flow.puml`](watch-flow.puml).

## Why it exists

Without suppression, the auto-watcher bounces: you stop game A, the next round
re-selects A, you stop it again, forever. The suppression reducer encodes three goals:

- don't immediately re-select a game that was just stopped or stalled,
- keep priority progression moving to the next game,
- don't loop back to a recently stalled game.

## What counts as a watch target

`can_earn_drop` (`rules.rs`) decides whether watching can
still earn minutes toward a drop; priority orchestration, target drops, the channel
allowlist and stall-recovery retargeting all go through it.

- **in-progress** drops (watch progress > 0, minutes remaining) and **upcoming** drops (locked,
  0 minutes, e.g. a campaign never watched before) are earnable alike.
- Whether an **unlinked** campaign counts is decided in one place, the drop's category
  (`get_category`): a drop whose game account is not linked is `NotLinked`, and never earnable,
  unless "Farm games you haven't linked" (`allow_unlinked_games`) is on, or "Farm unlinked badge
  and emote campaigns" (`enable_badges_emotes`) is on and the campaign has such a reward.
  `can_earn_drop` therefore always gets the category from `get_category`.
- Minutes of an unlinked campaign count, but Twitch hands the reward out only to a linked game
  account: it answers the claim with `ELIGIBLE_FOR_ALL` and `isUserAccountConnected: false`,
  claims nothing and keeps the drop as ready in the inventory. Such a drop is therefore not
  claimable (`needs_account_link` in `can_claim_drop`), a `drop-claim` event for it sends no
  claim, it unlocks no chained drop, and such an answer is no claim
  (`ClaimResult::needs_account_link`). A drop that gives a badge or an emote is left out of all
  of this: those are Twitch's own rewards and are claimed without a link.
- Campaigns that haven't started or have expired, and chained drops whose prerequisites
  aren't claimed yet, are excluded by hard blockers (`campaign_not_started`,
  `campaign_expired`, `missing_prerequisite_drops:*`, `preconditions_not_met`,
  `subscription_required`; see `is_hard_watching_blocker_reason`) regardless of category or
  settings.
- A chained drop's `missing_prerequisite_drops` hint is only refreshed by an inventory fetch.
  `derive` therefore drops it (`unlock_chained_drops`) once every prerequisite it names is
  claimed, or, with auto-claim on, fully watched with its last progress less than
  `CHAIN_UNLOCK_HOLD_MS` (3 min) ago. Otherwise the game would look empty between "drop 1 at
  100%" and the fetch after its claim, and the engine would leave it. The bound lets the game
  go when the claim keeps failing. A progress update that takes a drop to 100% also schedules
  that fetch.

For games the user did **not** rank, games that already have watch progress are ordered
before games with only fresh drops (`prefer_started_games` in `priority.rs`), so auto-selection finishes what it
started before opening a new campaign. The user's ranking always wins over this.

## When a higher-ranked game can be farmed again

The engine leaves a ranked game by design: a stall cooldown, a campaign that has not started
yet, a new campaign found by the hourly refresh. It must come back once that game can be
farmed again, or one stall on the top game costs hours on a lower one.
`compute_next_active_target_game` (`priority.rs`) therefore lets the best actionable game take
over a target that still has drops when the user ranked it above the target
(`is_ranked_above`: on the list and higher, or on the list while the target is not) and either

- nothing of the target is watched (idle, paused, the channel went offline), or
- the engine stands between two drops (`is_at_drop_boundary`): the drop it was farming, the
  last active drop, is fully watched, claimable, claimed or gone from the inventory.

In the middle of a drop the target stays, in both modes, so a game that comes and goes cannot
make the engine bounce. Without a ranking between the two games nothing changes: unranked
games are still finished one after the other. A reordered list switches at once, as before.
Every way the engine leaves a game sets a cooldown on it, so the game it just left is not the
best one and it does not flip back.

## Suppression state

`WatchEngineState` (in `watch_engine.rs`):

| Field                    | Meaning                                                                              |
| ------------------------ | ------------------------------------------------------------------------------------ |
| `suppressed_target_game` | The game currently hidden from auto-selection (`""` = none).                         |
| `suppression_reason`     | `ManualStop`, `StallStop` or none.                                                   |
| `suppressed_at`          | Timestamp the suppression started (none when unsuppressed); drives the hold windows. |

## Events

The reducer is event-driven. Events come from the effects (`sync`, stall stops) and from the
user's commands (`commands.rs`). The user cannot pick a target game: the target always comes
from the priority rules, and the commands only pause, resume or pick a channel.

| Event              | Effect                                                                     |
| ------------------ | -------------------------------------------------------------------------- |
| `WatchManualStart` | User started watching → clears **only** if it matches the suppressed game. |
| `WatchStop`        | Manual stop on the active target → suppress with reason `manual-stop`.     |
| `WatchStallStop`   | Stall-recovery stop → suppress with reason `stall-stop`.                   |
| `Sync`             | Periodic reconciliation from the current target + currently-watched game.  |

## Suppression rules

Two hold windows govern how long a game stays suppressed:

| Constant                          | Value             | Applies to  |
| --------------------------------- | ----------------- | ----------- |
| `MANUAL_STOP_SUPPRESSION_HOLD_MS` | `120_000` (2 min) | manual-stop |
| `STALL_STOP_SUPPRESSION_HOLD_MS`  | `60_000` (1 min)  | stall-stop  |

The windows exist only in `watch_engine.rs`. The UI counts down to `suppressionHoldUntil`, which
the engine sends with its snapshot (`hold_expires_at`).

### manual-stop

Starts immediately on `WatchStop`, which only `Command::Pause` sends. Pause also clears the
watched channel and turns auto-select off (`stop_watching`), so the engine picks nothing until
the user resumes, however long that takes. The suppression itself clears when:

- the user starts watching the same game (`WatchManualStart`: `Command::Resume`, or a channel
  picked in the "switch channel" popover), or
- a `sync` reports a **different** game is now being watched (clears immediately), or
- the app is idle / still on the same game **and** the 2-minute hold has elapsed.

So the hold only hides the stopped game as the target for 2 minutes. It does not restart
farming: auto-select stays off until `Command::Resume` (back to the last channel while it is
live, else auto-select on) or a channel pick. Starting a channel this way also lifts that
game's cooldown (`start_watching`).

### stall-stop

Starts on `WatchStallStop`. During the 1-minute hold, suppression always remains.
After the hold, on `sync`:

- if the **same** stalled game is still being watched → stay suppressed,
- if idle (nothing watched) or a **different** game is watched → clear.

This avoids bounce-back while still letting a stalled game re-enter the priority flow
once things stabilize.

> The engine also wakes up when a hold expires, so suppression resolves even when nothing
> else changed.

## Selectors

- `visible_target_game(state, active_target_game)` — the target to show/act on
  (`""` when suppressed).
- `is_target_suppressed(state, active_target_game)` — boolean check.
- `should_force_clear_watching(state, watching_game)` — safety clear so
  the app never keeps watching a now-suppressed game.
- `can_auto_select_game(state, game, can_watch_target)` — gate for the channel autopilot. After a
  manual stop the stopped game's channels stay listed (`display_target_game`), but the autopilot
  must not auto-pick them: the safety clear above would undo the pick at once, and a
  re-enabled auto-select would loop select/clear until the hold expires.

## Stall recovery flow

When a watched drop makes no progress within the no-progress window, `decide_no_progress_recovery`
runs these steps:

1. Detects the no-progress window has elapsed (shorter near the end of a drop).
2. Tries **channel-level recovery first** — switch to another eligible channel for
   the same drop. Channels already watched during this stall (`tried_channel_ids`) are never
   picked again, and a freshly switched-to channel gets `STALL_CHANNEL_SWITCH_GRACE_MS`
   (capped at the no-progress window) before the next recovery step.
3. Limits channel retries; once exhausted (or no channel is viable),
4. sets a **game cooldown** of `NO_PROGRESS_GAME_COOLDOWN_MS` (30 minutes) on the stalled game,
5. **retargets** to the next priority candidate (next _actionable_ game, else next
   priority entry anyway — so the list keeps moving),
6. applies `WatchStallStop` suppression on the stalled game.

The cooldown, not the suppression, is what keeps the engine away from the game: the stall-stop
hold ends after 1 minute, while the cooldown hides the game from orchestration
(`filter_for_orchestration`) for 10 or 30 minutes. A manual start of the game lifts it.

Shortly before the no-progress window ends, the engine asks for the inventory once
(`watch-engine: confirmation probe`), at most every `STALL_CONFIRMATION_PROBE_COOLDOWN_MS`, so
progress that Twitch reported late still counts before a recovery step.

Apart from stalls, `claim_probe` (`effects.rs`) fetches the inventory when the active drop should
be done by the clock but Twitch sent no `drop-claim` event, at most every
`CLAIM_PROBE_INTERVAL_MS` (5 minutes).

Before all that, after `SESSION_RENEW_MS` (4 minutes, `timers.rs`) without progress, the next
ping starts a **new playback session** on the same channel, at most every 4 minutes. Twitch
sometimes stops counting a session although its pings succeed.

Relevant constants in `stall.rs`:

| Constant                                       | Value         | Meaning                                    |
| ---------------------------------------------- | ------------- | ------------------------------------------ |
| `STALL_NO_PROGRESS_WINDOW_MS`                  | `15 * 60_000` | No-progress window (normal).               |
| `STALL_NO_PROGRESS_WINDOW_NEAR_END_MS`         | `3 * 60_000`  | Tighter window near a drop's end.          |
| `STALL_RECOVERY_COOLDOWN_MS`                   | `60_000`      | Min gap between recovery actions.          |
| `STALL_CHANNEL_SWITCH_GRACE_MS`                | `5 * 60_000`  | Grace for a new channel after a switch.    |
| `STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS`          | `2`           | Channel switches before retargeting.       |
| `STALL_MAX_CHANNEL_RECOVERY_ATTEMPTS_NEAR_END` | `1`           | Same, near a drop's end.                   |
| `STALL_CONFIRMATION_PROBE_COOLDOWN_MS`         | `60_000`      | Min gap between confirmation probes.       |
| `NO_FARMABLE_DROP_GRACE_MS`                    | `30_000`      | Wait before giving up on an empty target.  |
| `NO_FARMABLE_GAME_COOLDOWN_MS`                 | `10 * 60_000` | Cooldown for a game with no farmable drop. |
| `NO_PROGRESS_GAME_COOLDOWN_MS`                 | `30 * 60_000` | Cooldown for a persistently stalled game.  |

### When no channel of the target is live

While idle, `decide_idle_no_farmable` (`stall.rs`) moves on from a target nobody can be watched
on, with a `NO_FARMABLE_GAME_COOLDOWN_MS` cooldown, a retarget and a stall-stop:

- Drops restricted to specific channels: none of those channels is live. It moves on at once.
- Unrestricted drops: the game has no live drops channel at all (night, a niche game). It moves
  on only when the next game is actionable. The first empty list sets a marker and forces a new
  fetch; the engine gives up only if a list fetched after the marker is still empty and
  `NO_FARMABLE_DROP_GRACE_MS` has passed, so one empty or glitchy answer does not move the
  target. With nothing else to farm the target stays and the engine waits.

Both wait while the list is loading or is still the list of another game. Once the cooldown ends
the game is a candidate again.

The channel list is the game's directory: its 20 biggest drops streams. The channels of a
restricted campaign are often not among them. When the target has an allowlist and the
directory page has none of its channels, `TwitchService::channels_for_game` also asks for the
allowed channels by login (the first `MAX_ALLOWED_CHANNEL_LOOKUPS`, 100, in batches of 20) and
adds those that are live with the game. So "none of those channels is live" is true for the
allowed channels and not only for the top 20. If that lookup fails, the directory list is used
as it is.

### When the channel list cannot be fetched

A failed channel fetch (no network, a Twitch error, a game without a directory slug) sets a
retry pause on `ChannelStore` (`failures`, `retry_at`): 15 s after the first failure, doubling up
to 5 minutes (`channel_retry_delay` in `effects.rs`). Unforced fetches wait for it, and the engine
wakes when it ends. A success or a new target resets it, and opening the channel picker ends the
pause. Forced fetches (stall recovery, a changed allowlist) are not held back. Auth errors set no
pause: they log the user out or are fixed by a session refresh.

Only an error that a retry will not fix moves the target on: `GAME_SLUG_MISSING`, counted in
`permanent_failures`. After `CHANNEL_FETCH_MAX_FAILURES` (3) of them in a row, while idle with
auto-select on and no older channel list for the target, `decide_channel_fetch_failed`
(`stall.rs`) treats the game like one with no farmable channel: a `NO_FARMABLE_GAME_COOLDOWN_MS`
cooldown, a retarget to the next priority game and a stall-stop. Network errors never move the
target: every game would fail alike, and the user's ranking would be lost. Without a next game
the target stays and the fetch keeps retrying with the pause.

### When the inventory cannot be fetched

A failed inventory fetch is tried again after `INVENTORY_RETRY_MS` (2 minutes), and the pause
doubles with every failure in a row up to the normal refresh interval
(`inventory_retry_delay` in `inputs.rs`): 2, 4, 8, 16, 32, 60 minutes. A success resets it. A 429
from Twitch is its own error (`TwitchError::RateLimited`) and carries the `Retry-After` header:
the next inventory fetch, and the next channel fetch after a failed one, wait at least that
long. While the last inventory fetch failed, the engine's own probes (claim probe, stall
confirmation, PubSub reconcile) do not fetch (`inventory_backing_off`); the retry does, and so
does a refresh the user asks for.

The watch ping loop lives in `timers.rs` (every `WATCH_INTERVAL_MS = 20_000`, ± 2 s jitter); each successful ping is what advances
watch-time, so "no progress" is measured against it. Stats credit one minute per
`WATCH_PINGS_PER_MINUTE = 3` successful pings. A ping
(`TwitchService::send_watch_ping`) fetches the stream's lowest-quality HLS
media playlist and sends a HEAD request per segment; Twitch no longer credits the
old `minute-watched` spade event.

## Observability

The engine writes its decisions to `logs/engine.log` in the data folder
(`%APPDATA%\com.droppilot.app`). Useful keys:

- `watch: channel`: the watched channel changed
- `watch: new session`: a new playback session after minutes without progress
- `watch: minutes count again`: progress after a gap of 3 minutes or more
- `channels: auto-switch`
- `watch-engine: retarget`

A channel switch made by stall recovery is reported as an auto-switch with reason `recovery`
(alert, activity history and snapshot). So is the switch away from a live channel that cannot
earn the drop to another channel of the same game (`compute_auto_switch`); `priority` is only
for a switch to another game. The reason is display only: no rule reads it.

When Twitch no longer accepts the session, the app signs out and sends one notification
(`alerts::session_expired`, told like a watch error), because in the tray no window gets the
`auth-error` event.

## Tests

`cargo test` in `src-tauri/`. The rules are tested next to their code; `runtime.rs` runs the
whole loop against a fake Twitch with paused time.
