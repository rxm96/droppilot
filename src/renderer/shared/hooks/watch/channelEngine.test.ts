import { describe, expect, it } from "vitest";
import type { ChannelEntry, ChannelLiveDiff, WatchingState } from "@renderer/shared/types";
import {
  applyLiveDiff,
  buildChannelDiff,
  channelsAfterFetchFailure,
  computeAutoSwitchAction,
  isManualPriorityOverrideActive,
  isFreshCache,
  mergeChannelList,
  pickAutoSelectChannel,
  shouldClearTrackerAfterStaleResponse,
  shouldAutoSelectChannel,
  sortChannelsByViewers,
} from "./channelEngine";

const makeChannel = (overrides: Partial<ChannelEntry> = {}): ChannelEntry => ({
  id: "1",
  login: "alpha",
  displayName: "Alpha",
  title: "Streaming",
  viewers: 10,
  game: "Game",
  ...overrides,
});

describe("channelEngine helpers", () => {
  it("merges channel lists while preserving identical references", () => {
    const a = makeChannel();
    const prev = [a];
    const next = [makeChannel()];
    const merged = mergeChannelList(prev, next);
    expect(merged[0]).toBe(a);
  });

  it("builds a channel diff with viewer deltas and title changes", () => {
    const prev = [makeChannel({ viewers: 10, title: "Old" })];
    const next = [
      makeChannel({ viewers: 14, title: "New" }),
      makeChannel({ id: "2", login: "beta", displayName: "Beta", viewers: 5 }),
    ];
    const diff = buildChannelDiff(prev, next, 1_000);
    expect(diff?.addedIds).toEqual(["2"]);
    expect(diff?.updatedIds).toEqual(["1"]);
    expect(diff?.titleChangedIds).toEqual(["1"]);
    expect(diff?.viewerDeltaById["1"]).toBe(4);
  });

  it("returns null diff when lists are identical", () => {
    const prev = [makeChannel()];
    const next = [makeChannel()];
    const diff = buildChannelDiff(prev, next, 1_000);
    expect(diff).toBeNull();
  });

  it("applies live diffs and sorts when reason is not viewers", () => {
    const prev = [makeChannel({ id: "1", viewers: 10 }), makeChannel({ id: "2", viewers: 5 })];
    const payload: ChannelLiveDiff = {
      game: "Game",
      at: 1_000,
      source: "ws",
      reason: "stream-up",
      added: [makeChannel({ id: "3", viewers: 15 })],
      removedIds: [],
      updated: [],
    };
    const next = applyLiveDiff(prev, payload);
    expect(next[0].id).toBe("3");
  });

  it("sortChannelsByViewers orders by viewers descending", () => {
    const out = sortChannelsByViewers([
      makeChannel({ id: "a", viewers: 5 }),
      makeChannel({ id: "b", viewers: 20 }),
      makeChannel({ id: "c", viewers: 10 }),
    ]);
    expect(out.map((c) => c.id)).toEqual(["b", "c", "a"]);
  });

  it("sortChannelsByViewers breaks ties by displayName", () => {
    const out = sortChannelsByViewers([
      makeChannel({ id: "1", displayName: "Bravo", viewers: 10 }),
      makeChannel({ id: "2", displayName: "Alpha", viewers: 10 }),
    ]);
    expect(out.map((c) => c.displayName)).toEqual(["Alpha", "Bravo"]);
  });

  it("decides when to auto-select a channel", () => {
    const channels = [makeChannel()];
    const watching: WatchingState = null;
    expect(
      shouldAutoSelectChannel({
        allowWatching: true,
        autoSelectEnabled: true,
        canWatchTarget: true,
        channels,
        watching,
      }),
    ).toBe(true);
  });

  it("does not auto-select when allowlist is active and no channel matches", () => {
    const channels = [makeChannel({ id: "1", login: "alpha" })];
    const watching: WatchingState = null;
    expect(
      shouldAutoSelectChannel({
        allowWatching: true,
        autoSelectEnabled: true,
        canWatchTarget: true,
        channels,
        watching,
        channelAllowlist: { ids: ["999"], logins: [] },
      }),
    ).toBe(false);
  });

  it("computes auto-switch actions", () => {
    const channels = [makeChannel({ id: "2", displayName: "Beta" })];
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels,
      autoSwitchEnabled: true,
      forcePrioritySwitch: false,
      canWatchTarget: true,
    });
    expect(action.action).toBe("switch");
    if (action.action === "switch") {
      expect(action.reason).toBe("offline");
      expect(action.nextChannel.id).toBe("2");
    }
  });

  it("forces a switch on explicit priority retarget even when auto-switch is disabled", () => {
    const channels = [makeChannel({ id: "2", displayName: "Beta", game: "Other" })];
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels,
      autoSwitchEnabled: false,
      forcePrioritySwitch: true,
      canWatchTarget: true,
    });
    expect(action.action).toBe("switch");
    if (action.action === "switch") {
      expect(action.reason).toBe("priority");
      expect(action.nextChannel.id).toBe("2");
    }
  });

  it("calls a switch within the same game offline even when priority is forced", () => {
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching: { id: "1", name: "Alpha", game: "Game" },
      channels: [makeChannel({ id: "2", displayName: "Beta" })],
      autoSwitchEnabled: true,
      forcePrioritySwitch: true,
      canWatchTarget: true,
    });
    expect(action).toMatchObject({ action: "switch", reason: "offline" });
  });

  it("switches to an allowlisted channel when current channel is not allowlisted", () => {
    const channels = [
      makeChannel({ id: "1", login: "alpha", displayName: "Alpha" }),
      makeChannel({ id: "2", login: "beta", displayName: "Beta" }),
    ];
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels,
      autoSwitchEnabled: true,
      forcePrioritySwitch: true,
      canWatchTarget: true,
      channelAllowlist: { ids: ["2"], logins: [] },
    });
    expect(action.action).toBe("switch");
    if (action.action === "switch") {
      expect(action.reason).toBe("priority");
      expect(action.nextChannel.id).toBe("2");
    }
  });

  it("does not switch when current channel is already allowlisted", () => {
    const channels = [
      makeChannel({ id: "1", login: "alpha", displayName: "Alpha" }),
      makeChannel({ id: "2", login: "beta", displayName: "Beta" }),
    ];
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels,
      autoSwitchEnabled: true,
      forcePrioritySwitch: true,
      canWatchTarget: true,
      channelAllowlist: { ids: ["1", "2"], logins: [] },
    });
    expect(action.action).toBe("none");
  });

  it("clears watching when no channels remain", () => {
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels: [],
      autoSwitchEnabled: true,
      forcePrioritySwitch: false,
      canWatchTarget: true,
    });
    expect(action.action).toBe("clear");
  });

  it("clears watching when allowlist is active but no channel matches", () => {
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels: [makeChannel({ id: "2", login: "beta", displayName: "Beta" })],
      autoSwitchEnabled: true,
      forcePrioritySwitch: false,
      canWatchTarget: true,
      channelAllowlist: { ids: ["999"], logins: [] },
    });
    expect(action.action).toBe("clear");
  });

  it("clears when forced priority switch is active and current channel is not allowlisted", () => {
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    const action = computeAutoSwitchAction({
      allowWatching: true,
      watching,
      channels: [makeChannel({ id: "1", login: "alpha", displayName: "Alpha" })],
      autoSwitchEnabled: true,
      forcePrioritySwitch: true,
      canWatchTarget: true,
      channelAllowlist: { ids: ["999"], logins: [] },
    });
    expect(action.action).toBe("clear");
  });

  it("respects cache freshness helpers", () => {
    expect(
      isFreshCache({
        fetchedAt: 1_000,
        fetchedGame: "Game",
        game: "Game",
        now: 1_500,
        refreshWindowMs: 1_000,
      }),
    ).toBe(true);
  });

  it("activates manual override only for matching game and time window", () => {
    expect(
      isManualPriorityOverrideActive({
        manualWatchOverride: { at: 1_000, game: "Game" },
        targetGame: "Game",
        now: 1_500,
        windowMs: 1_000,
      }),
    ).toBe(true);
    expect(
      isManualPriorityOverrideActive({
        manualWatchOverride: { at: 1_000, game: "Other" },
        targetGame: "Game",
        now: 1_500,
        windowMs: 1_000,
      }),
    ).toBe(false);
    expect(
      isManualPriorityOverrideActive({
        manualWatchOverride: { at: 1_000, game: "Game" },
        targetGame: "Game",
        now: 3_000,
        windowMs: 1_000,
      }),
    ).toBe(false);
  });

  it("clears tracker subscriptions when stale responses arrive while tracking is disabled", () => {
    expect(
      shouldClearTrackerAfterStaleResponse({
        shouldTrackChannels: false,
      }),
    ).toBe(true);
    expect(
      shouldClearTrackerAfterStaleResponse({
        shouldTrackChannels: true,
      }),
    ).toBe(false);
  });
});

describe("pickAutoSelectChannel", () => {
  const a = makeChannel({ id: "a", login: "alpha", viewers: 50 });
  const b = makeChannel({ id: "b", login: "beta", viewers: 20 });
  it("picks the first channel in list order without an allowlist", () => {
    expect(pickAutoSelectChannel([a, b], null)).toBe(a);
  });
  it("picks the first channel the allowlist allows", () => {
    expect(pickAutoSelectChannel([a, b], { ids: [], logins: ["beta"] })).toBe(b);
  });
  it("returns null when nothing qualifies", () => {
    expect(pickAutoSelectChannel([], null)).toBeNull();
    expect(pickAutoSelectChannel([a], { ids: ["zzz"], logins: [] })).toBeNull();
  });
});

describe("channelsAfterFetchFailure", () => {
  const live = [makeChannel({ id: "1" }), makeChannel({ id: "2", login: "beta" })];

  it("keeps the last list for the same game, so a transient error does not stop watching", () => {
    const next = channelsAfterFetchFailure({
      prevList: live,
      fetchedGame: "Game",
      gameName: "Game",
    });
    expect(next).toBe(live);
    // the autopilot then has nothing to clear
    const watching: WatchingState = { id: "1", name: "Alpha", game: "Game" };
    expect(
      computeAutoSwitchAction({
        allowWatching: true,
        watching,
        channels: next,
        autoSwitchEnabled: true,
        forcePrioritySwitch: false,
        canWatchTarget: true,
      }),
    ).toEqual({ action: "none" });
  });

  it("empties the list when the previous list belongs to another game", () => {
    expect(
      channelsAfterFetchFailure({ prevList: live, fetchedGame: "Other", gameName: "Game" }),
    ).toEqual([]);
  });
});
