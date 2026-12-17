import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  useClaimProbe,
  useDropProgressPoll,
  useStallRecovery,
  useStalledGameCooldowns,
  useWatchEngine,
  useWatchingController,
  useWatchingSince,
  useWatchPing,
  useWatchSessionMeta,
  useWatchSuppressionSync,
  useChannels,
} from "@renderer/shared/hooks/watch";
import { useInventory, useInventoryRefresh } from "@renderer/shared/hooks/inventory";
import { usePriorityOrchestration } from "@renderer/shared/hooks/priority";
import { isGameInCooldown } from "@renderer/shared/hooks/watch/gameCooldowns";
import { deriveInventoryChanges } from "@renderer/shared/domain/inventory";
import { getCategory } from "@renderer/shared/utils";
import { isDemoShell } from "@renderer/shared/platform/demoShell";
import { isTauri } from "@renderer/shared/platform/appApi";
import {
  onEngineNotice,
  sendEngineCommand,
  useEngineSnapshot,
} from "@renderer/shared/platform/engineStore";
import type { ClaimStatus, InventoryItem } from "@renderer/shared/types";
import type { WatchStallTracker } from "@renderer/shared/hooks/watch/watchStallRecovery";
import { useStats } from "./useStats";

/**
 * The hooks `useAppModel` gets its engine state from. In demo mode these are the
 * React hooks that run an engine on the sample data. Otherwise the Rust engine runs,
 * so the same hooks only read its snapshot and turn user intents into engine
 * commands; the effect-only hooks do nothing. The choice is fixed per window, so hook order never
 * changes.
 */
export const localEngineHooks = {
  useWatchEngine,
  useWatchingController,
  useWatchSessionMeta,
  useWatchingSince,
  useStalledGameCooldowns,
  useInventory,
  useInventoryRefresh,
  useWatchPing,
  useDropProgressPoll,
  usePriorityOrchestration,
  useWatchSuppressionSync,
  useChannels,
  useClaimProbe,
  useStallRecovery,
  useStats,
};

type Hooks = typeof localEngineHooks;
const noop = () => {};
const noopAsync = async () => {};
const EMPTY_CHANGES = { added: new Set<string>(), updated: new Set<string>() };

const useBackendWatchEngine: Hooks["useWatchEngine"] = () => {
  const snap = useEngineSnapshot();
  return { state: snap.watchEngine, dispatchEvent: noop };
};

const useBackendWatchingController: Hooks["useWatchingController"] = () => {
  const snap = useEngineSnapshot();
  const setWatchingFromChannel = useCallback<
    ReturnType<Hooks["useWatchingController"]>["setWatchingFromChannel"]
  >((channel) => sendEngineCommand({ type: "startWatching", channel }), []);
  return {
    watching: snap.watching,
    setWatching: noop,
    setWatchingFromChannel,
    clearWatching: noop,
  };
};

const useBackendWatchSessionMeta: Hooks["useWatchSessionMeta"] = () => {
  const snap = useEngineSnapshot();
  return {
    lastWatchedChannelIdentity: snap.lastWatchedChannel,
    watchStartedAt: snap.watchStartedAt,
  };
};

const useBackendWatchingSince: Hooks["useWatchingSince"] = () => useEngineSnapshot().watchingSince;

const useBackendStalledGameCooldowns: Hooks["useStalledGameCooldowns"] = () => {
  const { cooldowns } = useEngineSnapshot();
  const isInCooldown = useCallback(
    (rawGame: string, now = Date.now()) => isGameInCooldown(cooldowns, rawGame, now),
    [cooldowns],
  );
  return { cooldowns, setCooldown: noop, clearCooldown: noop, isInCooldown };
};

/** Items of an inventory state (ready, or an error that kept the last items). */
export function inventoryItemsOf(snapshotInventory: {
  status: string;
  items?: InventoryItem[];
}): InventoryItem[] {
  return snapshotInventory.status === "ready" || snapshotInventory.status === "error"
    ? (snapshotInventory.items ?? [])
    : [];
}

const useBackendInventory: Hooks["useInventory"] = (isLinked, events, opts) => {
  const snap = useEngineSnapshot();
  const inventory = snap.inventory;
  const inventoryItems = useMemo(
    () => inventoryItemsOf(inventory as { status: string; items?: InventoryItem[] }),
    [inventory],
  );

  // New/updated drops flash briefly, like after a fetch in the React engine.
  const prevItemsRef = useRef<InventoryItem[]>(inventoryItems);
  const [inventoryChanges, setInventoryChanges] = useState(EMPTY_CHANGES);
  useEffect(() => {
    const prev = prevItemsRef.current;
    prevItemsRef.current = inventoryItems;
    if (prev === inventoryItems || prev.length === 0) return;
    setInventoryChanges(deriveInventoryChanges(prev, inventoryItems));
    const timer = window.setTimeout(() => setInventoryChanges(EMPTY_CHANGES), 1400);
    return () => window.clearTimeout(timer);
  }, [inventoryItems]);

  // Claims happen in Rust; the window shows the banner and the alert.
  const [claimStatus, setClaimStatus] = useState<ClaimStatus | null>(null);
  const onClaimed = events?.onClaimed;
  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (notice.kind === "claim-status") setClaimStatus(notice.status);
        if (notice.kind === "drop-claimed") onClaimed?.({ title: notice.title, game: notice.game });
      }),
    [onClaimed],
  );

  const allowBadges = opts?.allowUnlinkedBadgeEmotes ?? false;
  const allowGames = opts?.allowUnlinkedGames ?? false;
  const withCategories = useMemo(
    () =>
      inventoryItems.map((item) => ({
        item,
        category: getCategory(item, isLinked, allowBadges, allowGames),
      })),
    [inventoryItems, isLinked, allowBadges, allowGames],
  );
  const uniqueGames = useMemo(
    () => Array.from(new Set(inventoryItems.map((i) => i.game))).sort(),
    [inventoryItems],
  );
  // A window that opens on a running engine already has the inventory: refresh
  // it in the background instead of blanking the list.
  const inventoryReadyRef = useRef(false);
  inventoryReadyRef.current = inventory.status === "ready";
  const fetchInventory = useCallback(async (o?: { forceLoading?: boolean }) => {
    const forceLoading = o?.forceLoading === true && !inventoryReadyRef.current;
    sendEngineCommand({ type: "refreshInventory", forceLoading });
  }, []);
  const claimNowAll = useCallback(async () => sendEngineCommand({ type: "claimNow" }), []);

  return {
    inventory,
    inventoryItems,
    campaigns: snap.campaigns,
    campaignsLoading: inventory.status === "loading",
    inventoryRefreshing: snap.inventoryRefreshing,
    inventoryChanges,
    inventoryFetchedAt: snap.inventoryFetchedAt,
    fetchInventory,
    uniqueGames,
    setInventoryChanges,
    setInventoryFetchedAt: noop,
    progressAnchorByDropId: snap.progressAnchorByDropId,
    withCategories,
    claimStatus,
    setClaimStatus,
    claimNowAll,
    pollDropProgressOnce: noopAsync,
    pollDropProgressIfStale: noopAsync,
  } as ReturnType<Hooks["useInventory"]>;
};

const useBackendInventoryRefresh: Hooks["useInventoryRefresh"] = () => {
  const snap = useEngineSnapshot();
  return useMemo(
    () => ({
      mode: snap.inventoryRefreshNextAt ? (snap.watching ? "watching" : "idle") : null,
      lastRun: snap.inventoryFetchedAt ?? 0,
      nextAt: snap.inventoryRefreshNextAt,
    }),
    [snap.inventoryRefreshNextAt, snap.watching, snap.inventoryFetchedAt],
  );
};

const useBackendWatchPing: Hooks["useWatchPing"] = () => {
  const { watchStats } = useEngineSnapshot();
  return useMemo(
    () => ({
      lastOk: watchStats.lastOk,
      lastError: watchStats.lastError ? { message: watchStats.lastError } : null,
      nextAt: watchStats.nextAt,
    }),
    [watchStats],
  );
};

const useBackendPriorityOrchestration: Hooks["usePriorityOrchestration"] = () => {
  const snap = useEngineSnapshot();
  return {
    activeTargetGame: snap.activeTargetGame,
    setActiveTargetGame: noop,
    priorityPlan: null,
    effectivePriorityPlan: null,
    priorityOrder: [],
    priorityListPreemptionActive: snap.priorityListPreemptionActive,
    refreshPriorityPlan: noopAsync,
  } as unknown as ReturnType<Hooks["usePriorityOrchestration"]>;
};

const useBackendChannels: Hooks["useChannels"] = () => {
  const { channels } = useEngineSnapshot();
  return {
    channels: channels.channels,
    channelDiff: channels.diff,
    channelError: channels.error ? { message: channels.error } : null,
    channelsGame: channels.game,
    channelsLoading: channels.loading,
    channelsRefreshing: channels.refreshing,
    autoSwitch: channels.autoSwitch,
    fetchChannels: noopAsync,
  } as unknown as ReturnType<Hooks["useChannels"]>;
};

const useBackendStallRecovery: Hooks["useStallRecovery"] = () => {
  const { stallTracker } = useEngineSnapshot();
  const watchStallTrackerRef = useRef<WatchStallTracker | null>(stallTracker);
  watchStallTrackerRef.current = stallTracker;
  return { watchStallTrackerRef };
};

/** Stats are counted in Rust; the window reloads them when the engine counts. */
const useBackendStats: Hooks["useStats"] = (options) => {
  const stats = useStats(options);
  const { loadStats } = stats;
  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (notice.kind === "watch-minute" || notice.kind === "drop-claimed") void loadStats();
      }),
    [loadStats],
  );
  return { ...stats, bumpStats: noopAsync } as ReturnType<Hooks["useStats"]>;
};

export const backendEngineHooks: Hooks = {
  useWatchEngine: useBackendWatchEngine,
  useWatchingController: useBackendWatchingController,
  useWatchSessionMeta: useBackendWatchSessionMeta,
  useWatchingSince: useBackendWatchingSince,
  useStalledGameCooldowns: useBackendStalledGameCooldowns,
  useInventory: useBackendInventory,
  useInventoryRefresh: useBackendInventoryRefresh,
  useWatchPing: useBackendWatchPing,
  useDropProgressPoll: noop,
  usePriorityOrchestration: useBackendPriorityOrchestration,
  useWatchSuppressionSync: noop,
  useChannels: useBackendChannels,
  useClaimProbe: noop,
  useStallRecovery: useBackendStallRecovery,
  useStats: useBackendStats,
};

/**
 * True when the Rust engine drives; user intents then go to it as commands.
 * Not in a demo window, which runs the React engine on the sample data. Fixed
 * before the first render, so it never changes between renders.
 */
export const isEngineInBackend = (): boolean => isTauri() && !isDemoShell();

export const pickEngineHooks = (): Hooks =>
  isEngineInBackend() ? backendEngineHooks : localEngineHooks;
