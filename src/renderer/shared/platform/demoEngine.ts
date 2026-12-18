import {
  buildDemoInventory,
  buildDemoPriorityPlan,
  getDemoChannels,
} from "@renderer/shared/demoData";
import { buildCampaignsFromInventory } from "@renderer/shared/domain/inventory/inventoryCampaigns";
import type { ChannelEntry, WatchingState } from "@renderer/shared/types";
import { EMPTY_SNAPSHOT, type EngineCommand, type EngineSnapshot } from "./engineStore";

/**
 * Demo mode: the window shows sample data in place of the Rust engine's state.
 * Nothing is farmed. The commands the overview sends (pause, resume, pick a
 * channel) change the sample state so the buttons do what they say.
 */

const WATCH_PING_MS = 20_000;

const toWatching = (channel: ChannelEntry): Exclude<WatchingState, null> => ({
  id: channel.id,
  name: channel.displayName,
  game: channel.game,
  login: channel.login,
  channelId: channel.id,
  streamId: channel.streamId,
});

export function buildDemoSnapshot(now: number): EngineSnapshot {
  const items = buildDemoInventory(now);
  const target =
    buildDemoPriorityPlan(items, []).order.find((game) =>
      items.some((i) => i.game === game && i.status === "progress"),
    ) ?? "";
  const channels = getDemoChannels(target);
  const first = channels[0];
  const progressAnchorByDropId = Object.fromEntries(
    items.filter((i) => i.status === "progress").map((i) => [i.id, now]),
  );
  return {
    ...EMPTY_SNAPSHOT,
    inventory: { status: "ready", items },
    inventoryFetchedAt: now,
    progressAnchorByDropId,
    campaigns: buildCampaignsFromInventory(items, now),
    watching: first ? toWatching(first) : null,
    watchStartedAt: first ? now : null,
    watchingSince: first ? now : null,
    lastWatchedChannel: first ? { id: first.id, login: first.login } : null,
    activeTargetGame: target,
    targetGame: target,
    displayTargetGame: target,
    channels: { ...EMPTY_SNAPSHOT.channels, channels, game: target },
    watchStats: { lastOk: now, lastError: null, nextAt: now + WATCH_PING_MS },
  };
}

const watch = (s: EngineSnapshot, channel: ChannelEntry, now: number): EngineSnapshot => ({
  ...s,
  watching: toWatching(channel),
  watchStartedAt: now,
  watchingSince: s.watching ? s.watchingSince : now,
  lastWatchedChannel: { id: channel.id, login: channel.login },
  autoSelectEnabled: true,
});

export function applyDemoCommand(
  s: EngineSnapshot,
  command: EngineCommand,
  now: number,
): EngineSnapshot {
  switch (command.type) {
    case "startWatching":
      return { ...watch(s, command.channel, now), manualPickChannelId: null };
    case "pickChannel":
      return {
        ...watch(s, command.channel, now),
        manualPickChannelId: command.channel.id,
        channelPickerOpen: false,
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
      return { ...next, manualPickChannelId: null, channelPickerOpen: false };
    }
    case "setChannelPickerOpen":
      return { ...s, channelPickerOpen: command.open };
    case "refreshInventory":
    case "claimNow":
      return s;
  }
}
