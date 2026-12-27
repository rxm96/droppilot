import { useMemo } from "react";
import type {
  AuthState,
  ChannelDiff,
  ChannelTrackerStatus,
  ErrorInfo,
  InventoryState,
  ProfileState,
  StatsState,
  UserPubSubStatus,
  WatchingState,
} from "@renderer/shared/types";
import type { ActiveDropInfo } from "@renderer/shared/hooks/inventory";
import type { InventoryRefreshState, WatchStats } from "./engineHooks";
import { getPerfSnapshot } from "@renderer/shared/utils/perfStore";

type Params = {
  /** Whether the debug view is open. Nothing else reads the snapshot. */
  enabled: boolean;
  appVersion: string;
  authStatus: AuthState["status"];
  isLinked: boolean;
  demoMode: boolean;
  profile: ProfileState;
  watching: WatchingState;
  targetGame: string;
  inventory: InventoryState;
  inventoryItemsCount: number;
  inventoryRefreshing: boolean;
  inventoryFetchedAt: number | null;
  inventoryRefresh: InventoryRefreshState;
  channelsCount: number;
  channelsLoading: boolean;
  channelsRefreshing?: boolean;
  channelDiff?: ChannelDiff | null;
  channelError: ErrorInfo | null;
  autoClaim: boolean;
  autoSelectEnabled: boolean;
  autoSwitchEnabled: boolean;
  obeyPriority: boolean;
  allowWatching: boolean;
  refreshMinMs: number;
  refreshMaxMs: number;
  watchStats: WatchStats;
  activeDropInfo: ActiveDropInfo | null;
  activeTargetGame: string;
  stats: StatsState;
  trackerStatus: ChannelTrackerStatus | null;
  userPubSubStatus: UserPubSubStatus | null;
};

/** The state the debug view shows and copies. */
export type DebugSnapshot = NonNullable<ReturnType<typeof useDebugSnapshot>>;

/**
 * `null` unless `enabled`: the watched drop changes every second, and a closed
 * debug view should not have the snapshot rebuilt for it each time.
 */
export function useDebugSnapshot({
  enabled,
  appVersion,
  authStatus,
  isLinked,
  demoMode,
  profile,
  watching,
  targetGame,
  inventory,
  inventoryItemsCount,
  inventoryRefreshing,
  inventoryFetchedAt,
  inventoryRefresh,
  channelsCount,
  channelsLoading,
  channelsRefreshing,
  channelDiff,
  channelError,
  autoClaim,
  autoSelectEnabled,
  autoSwitchEnabled,
  obeyPriority,
  allowWatching,
  refreshMinMs,
  refreshMaxMs,
  watchStats,
  activeDropInfo,
  activeTargetGame,
  stats,
  trackerStatus,
  userPubSubStatus,
}: Params) {
  return useMemo(() => {
    if (!enabled) return null;
    return {
      appVersion,
      auth: { status: authStatus, linked: isLinked, demoMode },
      profile:
        profile.status === "ready"
          ? { status: profile.status, displayName: profile.displayName, login: profile.login }
          : { status: profile.status },
      watching,
      targetGame,
      inventory: {
        status: inventory.status,
        items: inventoryItemsCount,
        refreshing: inventoryRefreshing,
        fetchedAt: inventoryFetchedAt,
      },
      inventoryRefresh: {
        mode: inventoryRefresh.mode,
        lastRun: inventoryRefresh.lastRun ? new Date(inventoryRefresh.lastRun).toISOString() : null,
        nextAt: inventoryRefresh.nextAt ? new Date(inventoryRefresh.nextAt).toISOString() : null,
      },
      channels: {
        count: channelsCount,
        loading: channelsLoading,
        refreshing: channelsRefreshing ?? false,
        diff: channelDiff
          ? {
              at: channelDiff.at,
              added: channelDiff.addedIds.length,
              removed: channelDiff.removedIds.length,
              updated: channelDiff.updatedIds.length,
            }
          : null,
        error: channelError ? { code: channelError.code, message: channelError.message } : null,
      },
      tracker: trackerStatus,
      userPubSub: userPubSubStatus,
      automation: {
        autoClaim,
        autoSelectEnabled,
        autoSwitchEnabled,
        obeyPriority,
        allowWatching,
        refreshMinMs,
        refreshMaxMs,
      },
      watch: {
        lastOk: watchStats.lastOk,
        nextAt: watchStats.nextAt,
        error: watchStats.lastError
          ? { code: watchStats.lastError.code, message: watchStats.lastError.message }
          : null,
      },
      activeDropInfo,
      priority: {
        activeTargetGame,
      },
      perf: getPerfSnapshot(),
      stats: stats.status === "ready" ? stats.data : { status: stats.status },
    };
  }, [
    activeDropInfo,
    activeTargetGame,
    appVersion,
    authStatus,
    autoClaim,
    autoSelectEnabled,
    autoSwitchEnabled,
    channelError,
    channelsCount,
    channelsLoading,
    channelsRefreshing,
    channelDiff,
    demoMode,
    enabled,
    inventory.status,
    inventoryFetchedAt,
    inventoryItemsCount,
    inventoryRefresh.lastRun,
    inventoryRefresh.mode,
    inventoryRefresh.nextAt,
    inventoryRefreshing,
    isLinked,
    obeyPriority,
    profile,
    allowWatching,
    refreshMaxMs,
    refreshMinMs,
    stats,
    targetGame,
    trackerStatus,
    userPubSubStatus,
    watchStats.lastError,
    watchStats.lastOk,
    watchStats.nextAt,
    watching,
  ]);
}
