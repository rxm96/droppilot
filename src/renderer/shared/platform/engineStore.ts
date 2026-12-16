import { useSyncExternalStore } from "react";
import type {
  AutoSwitchInfo,
  CampaignSummary,
  ChannelDiff,
  ChannelEntry,
  ClaimStatus,
  InventoryState,
  WatchingState,
} from "@renderer/shared/types";
import type { WatchEngineState } from "@renderer/shared/hooks/watch/watchEngine";
import type { WatchStallTracker } from "@renderer/shared/hooks/watch/watchStallRecovery";
import type { InvokeFn, ListenFn } from "./tauriBridge";
import { subscribe } from "./tauriBridge";

/**
 * The Rust engine's state as the UI sees it (`src-tauri/src/engine/snapshot.rs`).
 * Only state, no derivations: the renderer runs its usual pure functions on it.
 */
export type EngineSnapshot = {
  inventory: InventoryState;
  inventoryFetchedAt: number | null;
  inventoryRefreshing: boolean;
  progressAnchorByDropId: Record<string, number>;
  campaigns: CampaignSummary[];
  watching: WatchingState;
  watchStartedAt: number | null;
  watchingSince: number | null;
  lastWatchedChannel: { id: string; login: string } | null;
  autoSelectEnabled: boolean;
  watchEngine: WatchEngineState;
  cooldowns: Record<string, number>;
  manualWatchOverride: { at: number; game: string } | null;
  manualPickChannelId: string | null;
  channelPickerOpen: boolean;
  activeTargetGame: string;
  priorityListPreemptionActive: boolean;
  channels: {
    channels: ChannelEntry[];
    game: string;
    loading: boolean;
    refreshing: boolean;
    error: string | null;
    diff: ChannelDiff | null;
    autoSwitch: AutoSwitchInfo | null;
  };
  watchStats: { lastOk: number; lastError: string | null; nextAt: number };
  inventoryRefreshNextAt: number;
  stallTracker: WatchStallTracker | null;
};

/** Engine events the window reacts to (alerts, stats reload, claim banner). */
export type EngineNotice =
  | { kind: "watch-minute"; game: string }
  | { kind: "drop-claimed"; title: string; game: string }
  | { kind: "claim-status"; status: ClaimStatus }
  | { kind: "auth-error"; message: string; loggedOut: boolean };

/** What the UI asks the engine to do (`UiCommand` in `src-tauri/src/app/commands.rs`). */
export type EngineCommand =
  | { type: "startWatching"; channel: ChannelEntry }
  | { type: "pause" }
  | { type: "resume" }
  | { type: "pickChannel"; channel: ChannelEntry }
  | { type: "returnToAuto" }
  | { type: "setChannelPickerOpen"; open: boolean }
  | { type: "refreshInventory"; forceLoading: boolean }
  | { type: "claimNow" };

export const EMPTY_SNAPSHOT: EngineSnapshot = {
  inventory: { status: "idle" },
  inventoryFetchedAt: null,
  inventoryRefreshing: false,
  progressAnchorByDropId: {},
  campaigns: [],
  watching: null,
  watchStartedAt: null,
  watchingSince: null,
  lastWatchedChannel: null,
  autoSelectEnabled: true,
  watchEngine: { suppressedTargetGame: "", suppressionReason: null, suppressedAt: null },
  cooldowns: {},
  manualWatchOverride: null,
  manualPickChannelId: null,
  channelPickerOpen: false,
  activeTargetGame: "",
  priorityListPreemptionActive: false,
  channels: {
    channels: [],
    game: "",
    loading: false,
    refreshing: false,
    error: null,
    diff: null,
    autoSwitch: null,
  },
  watchStats: { lastOk: 0, lastError: null, nextAt: 0 },
  inventoryRefreshNextAt: 0,
  stallTracker: null,
};

type Store = {
  snapshot: EngineSnapshot;
  listeners: Set<() => void>;
  noticeHandlers: Set<(notice: EngineNotice) => void>;
  invoke: InvokeFn | null;
};

const store: Store = {
  snapshot: EMPTY_SNAPSHOT,
  listeners: new Set(),
  noticeHandlers: new Set(),
  invoke: null,
};

/**
 * Takes over the parts Rust sent. Events carry only what changed, so the other
 * parts keep their identity and nothing derived from them is computed again.
 */
export function applySnapshotPatch(current: EngineSnapshot, patch: unknown): EngineSnapshot {
  if (!patch || typeof patch !== "object") return current;
  return { ...current, ...(patch as Partial<EngineSnapshot>) };
}

function setSnapshot(patch: unknown) {
  const next = applySnapshotPatch(store.snapshot, patch);
  if (next === store.snapshot) return;
  store.snapshot = next;
  for (const l of store.listeners) l();
}

/** Connects the store to Rust. Called once by `installTauriApi`. */
export function startEngineStore(invoke: InvokeFn, listen: ListenFn): void {
  store.invoke = invoke;
  subscribe(listen, "engine/notice", (payload) => {
    for (const h of store.noticeHandlers) h(payload as EngineNotice);
  });
  // A new window starts from the last state (the engine kept running in the tray).
  // Listening first: a change between loading and listening would be lost.
  void listen("engine/snapshot", setSnapshot).then(() =>
    invoke("engine_snapshot").then(setSnapshot),
  );
}

export function sendEngineCommand(command: EngineCommand): void {
  void store.invoke?.("engine_command", { payload: command });
}

export function onEngineNotice(handler: (notice: EngineNotice) => void): () => void {
  store.noticeHandlers.add(handler);
  return () => store.noticeHandlers.delete(handler);
}

const subscribeStore = (listener: () => void) => {
  store.listeners.add(listener);
  return () => store.listeners.delete(listener);
};
const getSnapshot = () => store.snapshot;

export function useEngineSnapshot(): EngineSnapshot {
  return useSyncExternalStore(subscribeStore, getSnapshot, getSnapshot);
}

/** Test hook: feed a snapshot without Tauri. */
export function __setEngineSnapshotForTests(next: unknown): void {
  setSnapshot(next);
}
