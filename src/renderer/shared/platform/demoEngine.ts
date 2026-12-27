import { buildDemoInventory, getDemoChannels } from "@renderer/shared/demoData";
import { buildCampaignsFromInventory } from "@renderer/shared/domain/inventory/inventoryCampaigns";
import type { ChannelEntry, WatchingState } from "@renderer/shared/types";
import type { ActivityEntry } from "@renderer/shared/utils/activityFeed";
import {
  EMPTY_SNAPSHOT,
  type EngineCommand,
  type EngineSnapshot,
  type EngineTargetDrops,
} from "./engineStore";

/**
 * Demo mode: the window shows sample data in place of the Rust engine's state.
 * Nothing is farmed. The commands the overview sends (pause, resume, pick a
 * channel) change the sample state so the buttons do what they say.
 */

const WATCH_PING_MS = 20_000;
const MIN = 60_000;

/**
 * A sample hold, so the overview's hold sentence can be seen in demo mode:
 * add `?demoHold` to the demo window's URL. Without it the demo shows the
 * normal earning state.
 */
export function parseDemoHold(search: string): boolean {
  return new URLSearchParams(search).has("demoHold");
}

const toWatching = (channel: ChannelEntry): Exclude<WatchingState, null> => ({
  id: channel.id,
  name: channel.displayName,
  game: channel.game,
  login: channel.login,
  channelId: channel.id,
  streamId: channel.streamId,
});

/**
 * The engine's word on the target's drops (`engine/target.rs`), as far as the
 * sample data needs it: the drop in progress with the fewest minutes left is
 * the active one, and it earns minutes while a channel is watched.
 */
function demoTargetDrops(s: EngineSnapshot, now: number): EngineTargetDrops {
  const items = s.inventory.status === "ready" ? s.inventory.items : [];
  const drops = s.displayTargetGame ? items.filter((i) => i.game === s.displayTargetGame) : [];
  const left = (i: (typeof drops)[number]) => i.requiredMinutes - i.earnedMinutes;
  const [active] = drops
    .filter((i) => i.status === "progress" && left(i) > 0)
    .sort((a, b) => left(a) - left(b));
  return {
    totalDrops: drops.length,
    claimedDrops: drops.filter((i) => i.status === "claimed").length,
    canWatchTarget: Boolean(active),
    activeDrop: active
      ? {
          id: active.id,
          title: active.title,
          requiredMinutes: active.requiredMinutes,
          earnedMinutes: active.earnedMinutes,
          progressAnchorAt: s.watching ? now : null,
        }
      : null,
  };
}

/** Call when the watched channel changes: the live minutes then start at `now`. */
const withTargetDrops = (s: EngineSnapshot, now: number): EngineSnapshot => ({
  ...s,
  targetDrops: demoTargetDrops(s, now),
});

export function buildDemoSnapshot(now: number, hold = false): EngineSnapshot {
  const items = buildDemoInventory(now);
  const target = items.find((i) => i.status === "progress")?.game ?? "";
  const channels = getDemoChannels(target);
  const first = channels[0];
  const earning: EngineSnapshot = {
    ...EMPTY_SNAPSHOT,
    inventory: { status: "ready", items },
    inventoryFetchedAt: now,
    campaigns: buildCampaignsFromInventory(items, now),
    watching: first ? toWatching(first) : null,
    watchingSince: first ? now : null,
    activeTargetGame: target,
    targetGame: target,
    displayTargetGame: target,
    channels: { ...EMPTY_SNAPSHOT.channels, channels, game: target },
    watchStats: { lastOk: now, lastError: null, nextAt: now + WATCH_PING_MS },
  };
  if (!hold) return withTargetDrops(earning, now);
  // The engine gave up on the target and found no other game: it clears both
  // targets and the game waits out its cooldown (engine/priority.rs).
  return withTargetDrops(
    {
      ...earning,
      watching: null,
      watchingSince: null,
      activeTargetGame: "",
      targetGame: "",
      displayTargetGame: "",
      cooldowns: { [target]: now + 9 * MIN },
    },
    now,
  );
}

const MINUTE_MS = 60_000;

/** Sample activity history: one entry of each kind, the newest first. */
export function buildDemoActivity(now: number): ActivityEntry[] {
  const items = buildDemoInventory(now);
  const game = items.find((i) => i.status === "progress")?.game ?? "Demo";
  const claimed = items.find((i) => i.status === "claimed");
  const [first, second] = getDemoChannels(game);
  return [
    {
      id: 4,
      at: now - 12 * MINUTE_MS,
      kind: "drop-claimed",
      title: claimed?.title ?? "Demo Drop",
      game: claimed?.game ?? game,
    },
    {
      id: 3,
      at: now - 47 * MINUTE_MS,
      kind: "auto-switch",
      reason: "offline",
      from: second?.displayName ?? null,
      to: first?.displayName ?? "",
    },
    { id: 2, at: now - 95 * MINUTE_MS, kind: "new-drops", count: 3, games: [game] },
    {
      id: 1,
      at: now - 180 * MINUTE_MS,
      kind: "watch-error",
      code: "watch.ping_failed",
      message: "Watch ping failed",
    },
  ];
}

const watch = (s: EngineSnapshot, channel: ChannelEntry, now: number): EngineSnapshot =>
  withTargetDrops(
    {
      ...s,
      watching: toWatching(channel),
      watchingSince: s.watching ? s.watchingSince : now,
      autoSelectEnabled: true,
    },
    now,
  );

export function applyDemoCommand(
  s: EngineSnapshot,
  command: EngineCommand,
  now: number,
): EngineSnapshot {
  switch (command.type) {
    case "pickChannel":
      return {
        ...watch(s, command.channel, now),
        manualPickChannelId: command.channel.id,
      };
    case "pause":
      return withTargetDrops(
        {
          ...s,
          watching: null,
          watchingSince: null,
          autoSelectEnabled: false,
          manualPickChannelId: null,
        },
        now,
      );
    case "resume":
    case "returnToAuto": {
      const auto = s.channels.channels[0];
      const next = auto ? watch(s, auto, now) : { ...s, autoSelectEnabled: true };
      return { ...next, manualPickChannelId: null };
    }
    case "setChannelPickerOpen":
    case "refreshInventory":
    case "claimNow":
      return s;
  }
}
