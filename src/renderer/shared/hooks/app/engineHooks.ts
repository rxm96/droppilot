import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { deriveInventoryChanges } from "@renderer/shared/domain/inventory";
import { getCategory } from "@renderer/shared/utils";
import {
  onEngineNotice,
  sendEngineCommand,
  useEngineSnapshot,
} from "@renderer/shared/platform/engineStore";
import type { ClaimStatus, ErrorInfo, InventoryItem } from "@renderer/shared/types";
import { useStats } from "./useStats";

/**
 * Views of the engine snapshot for `useAppModel`. The engine runs in Rust (or is
 * sample data in demo mode); these hooks only read its state and turn user
 * intents into engine commands.
 */

const EMPTY_CHANGES = { added: new Set<string>(), updated: new Set<string>() };

/** Items of an inventory state (ready, or an error that kept the last items). */
export function inventoryItemsOf(snapshotInventory: {
  status: string;
  items?: InventoryItem[];
}): InventoryItem[] {
  return snapshotInventory.status === "ready" || snapshotInventory.status === "error"
    ? (snapshotInventory.items ?? [])
    : [];
}

type InventoryOptions = {
  isLinked: boolean;
  allowUnlinkedBadgeEmotes: boolean;
  allowUnlinkedGames: boolean;
  onClaimed?: (drop: { title: string; game: string }) => void;
};

export function useEngineInventory({
  isLinked,
  allowUnlinkedBadgeEmotes,
  allowUnlinkedGames,
  onClaimed,
}: InventoryOptions) {
  const snap = useEngineSnapshot();
  const inventory = snap.inventory;
  const inventoryItems = useMemo(
    () => inventoryItemsOf(inventory as { status: string; items?: InventoryItem[] }),
    [inventory],
  );

  // New/updated drops flash briefly after a fetch.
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
  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (notice.kind === "claim-status") setClaimStatus(notice.status);
        if (notice.kind === "drop-claimed") onClaimed?.({ title: notice.title, game: notice.game });
      }),
    [onClaimed],
  );

  const withCategories = useMemo(
    () =>
      inventoryItems.map((item) => ({
        item,
        category: getCategory(item, isLinked, allowUnlinkedBadgeEmotes, allowUnlinkedGames),
      })),
    [inventoryItems, isLinked, allowUnlinkedBadgeEmotes, allowUnlinkedGames],
  );
  const fetchInventory = useCallback(async () => {
    sendEngineCommand({ type: "refreshInventory" });
  }, []);
  const claimNowAll = useCallback(async () => sendEngineCommand({ type: "claimNow" }), []);

  return {
    inventory,
    inventoryItems,
    campaigns: snap.campaigns,
    inventoryRefreshing: snap.inventoryRefreshing,
    inventoryChanges,
    inventoryFetchedAt: snap.inventoryFetchedAt,
    fetchInventory,
    progressAnchorByDropId: snap.progressAnchorByDropId,
    withCategories,
    claimStatus,
    setClaimStatus,
    claimNowAll,
  };
}

export type InventoryRefreshState = {
  mode: "watching" | "idle" | null;
  lastRun: number;
  nextAt: number;
};

/** When the engine checks the inventory next. */
export function useInventoryRefreshInfo(): InventoryRefreshState {
  const snap = useEngineSnapshot();
  return useMemo(
    () => ({
      mode: snap.inventoryRefreshNextAt ? (snap.watching ? "watching" : "idle") : null,
      lastRun: snap.inventoryFetchedAt ?? 0,
      nextAt: snap.inventoryRefreshNextAt,
    }),
    [snap.inventoryRefreshNextAt, snap.watching, snap.inventoryFetchedAt],
  );
}

export type WatchStats = {
  lastOk: number;
  lastError: ErrorInfo | null;
  nextAt: number;
};

/** The watch pings: last success, last error, next ping. */
export function useWatchStats(): WatchStats {
  const { watchStats } = useEngineSnapshot();
  return useMemo(
    () => ({
      lastOk: watchStats.lastOk,
      lastError: watchStats.lastError ? { message: watchStats.lastError } : null,
      nextAt: watchStats.nextAt,
    }),
    [watchStats],
  );
}

/** Live channels of the target game. */
export function useEngineChannels() {
  const { channels } = useEngineSnapshot();
  return useMemo(
    () => ({
      channels: channels.channels,
      channelDiff: channels.diff,
      channelError: channels.error ? { message: channels.error } : null,
      channelsGame: channels.game,
      channelsLoading: channels.loading,
      channelsRefreshing: channels.refreshing,
      autoSwitch: channels.autoSwitch,
    }),
    [channels],
  );
}

/** Stats are counted in Rust; the window reloads them when the engine counts. */
export function useEngineStats(demoMode: boolean) {
  const stats = useStats({ demoMode });
  const { loadStats } = stats;
  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (notice.kind === "watch-minute" || notice.kind === "drop-claimed") void loadStats();
      }),
    [loadStats],
  );
  return stats;
}
