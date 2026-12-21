import { buildDemoInventory, getDemoChannels } from "@renderer/shared/demoData";
import { buildCampaignsFromInventory } from "@renderer/shared/domain/inventory/inventoryCampaigns";
import type { ChannelEntry, WatchingState } from "@renderer/shared/types";
import { EMPTY_SNAPSHOT, type EngineCommand, type EngineSnapshot } from "./engineStore";

/**
 * Demo mode: the window shows sample data in place of the Rust engine's state.
 * Nothing is farmed. The commands the overview sends (pause, resume, pick a
 * channel) change the sample state so the buttons do what they say.
 */

const WATCH_PING_MS = 20_000;
const MIN = 60_000;

/**
 * A sample hold, so the overview's hold sentences can be seen in demo mode:
 * add `?demoHold=stall-stop` or `?demoHold=cooldown` to the demo window's URL.
 * Without it the demo shows the normal earning state.
 */
export type DemoHold = "stall-stop" | "cooldown";

export function parseDemoHold(search: string): DemoHold | null {
  const value = new URLSearchParams(search).get("demoHold");
  return value === "stall-stop" || value === "cooldown" ? value : null;
}

const toWatching = (channel: ChannelEntry): Exclude<WatchingState, null> => ({
  id: channel.id,
  name: channel.displayName,
  game: channel.game,
  login: channel.login,
  channelId: channel.id,
  streamId: channel.streamId,
});

export function buildDemoSnapshot(now: number, hold: DemoHold | null = null): EngineSnapshot {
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
  const stopped = { ...earning, watching: null, watchStartedAt: null, watchingSince: null };
  if (hold === "cooldown") {
    // The target game counted no minutes earlier and waits out its cooldown.
    return { ...stopped, cooldowns: { [target]: now + 18 * MIN } };
  }
  // Stall-stop: the engine left the game; it is suppressed (the target reads
  // empty) and its cooldown says when it is tried again (engine/state.rs).
  return {
    ...stopped,
    targetGame: "",
    displayTargetGame: "",
    watchEngine: {
      suppressedTargetGame: target,
      suppressionReason: "stall-stop",
      suppressedAt: now,
    },
    cooldowns: { [target]: now + 9 * MIN },
  };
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
