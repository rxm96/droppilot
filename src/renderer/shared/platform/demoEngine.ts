import { buildDemoInventory, getDemoChannels } from "@renderer/shared/demoData";
import { buildCampaignsFromInventory } from "@renderer/shared/domain/inventory/inventoryCampaigns";
import type { ChannelEntry, WatchingState } from "@renderer/shared/types";
import type { ActivityEntry } from "@renderer/shared/utils/activityFeed";
import { EMPTY_SNAPSHOT, type EngineCommand, type EngineSnapshot } from "./engineStore";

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

export function buildDemoSnapshot(now: number, hold = false): EngineSnapshot {
  const items = buildDemoInventory(now);
  const target = items.find((i) => i.status === "progress")?.game ?? "";
  const channels = getDemoChannels(target);
  const first = channels[0];
  const progressAnchorByDropId = Object.fromEntries(
    items.filter((i) => i.status === "progress").map((i) => [i.id, now]),
  );
  const earning: EngineSnapshot = {
    ...EMPTY_SNAPSHOT,
    inventory: { status: "ready", items },
    inventoryFetchedAt: now,
    progressAnchorByDropId,
    campaigns: buildCampaignsFromInventory(items, now),
    watching: first ? toWatching(first) : null,
    watchStartedAt: first ? now : null,
    watchingSince: first ? now : null,
    activeTargetGame: target,
    targetGame: target,
    displayTargetGame: target,
    channels: { ...EMPTY_SNAPSHOT.channels, channels, game: target },
    watchStats: { lastOk: now, lastError: null, nextAt: now + WATCH_PING_MS },
  };
  if (!hold) return earning;
  // The engine gave up on the target and found no other game: it clears both
  // targets and the game waits out its cooldown (engine/priority.rs).
  return {
    ...earning,
    watching: null,
    watchStartedAt: null,
    watchingSince: null,
    activeTargetGame: "",
    targetGame: "",
    displayTargetGame: "",
    cooldowns: { [target]: now + 9 * MIN },
  };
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

const watch = (s: EngineSnapshot, channel: ChannelEntry, now: number): EngineSnapshot => ({
  ...s,
  watching: toWatching(channel),
  watchStartedAt: now,
  watchingSince: s.watching ? s.watchingSince : now,
  autoSelectEnabled: true,
});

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
      return {
        ...s,
        watching: null,
        watchStartedAt: null,
        watchingSince: null,
        autoSelectEnabled: false,
        manualPickChannelId: null,
      };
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
