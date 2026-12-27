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
import type { ChannelAllowlist } from "@renderer/shared/domain/dropDomain";
import type { InvokeFn, ListenFn } from "./appApi";
import { subscribe } from "./appApi";

/** Stall recovery's memory of the watched stream (`engine/stall.rs`). */
export type WatchStallTracker = {
  key: string;
  lastEarnedMinutes: number;
  lastProgressAt: number;
  lastActionAt: number;
  recoveryCount: number;
  /** Channels already watched during this stall (never switched back to). */
  triedChannelIds?: string[];
  /** When recovery last switched channels; starts the new channel's grace period. */
  lastSwitchAt?: number;
};

/** The drop the engine farms, without the minutes that move with the clock. */
export type EngineActiveDrop = {
  id: string;
  title: string;
  requiredMinutes: number;
  /** What the inventory says, without the minutes watched since. */
  earnedMinutes: number;
  /** From when watched minutes count on top; null: the drop gains nothing live. */
  progressAnchorAt: number | null;
};

/** What the engine says about the drops of the shown target (`engine/target.rs`). */
export type EngineTargetDrops = {
  totalDrops: number;
  claimedDrops: number;
  /** The target has a drop watching can earn. */
  canWatchTarget: boolean;
  activeDrop: EngineActiveDrop | null;
};

/**
 * The Rust engine's state as the UI sees it (`src-tauri/src/engine/snapshot.rs`),
 * with the engine's own decisions (target game, channel allowlist, target drops).
 * In demo mode it holds sample data (`demoEngine.ts`).
 */
export type EngineSnapshot = {
  inventory: InventoryState;
  inventoryFetchedAt: number | null;
  inventoryRefreshing: boolean;
  campaigns: CampaignSummary[];
  watching: WatchingState;
  watchingSince: number | null;
  autoSelectEnabled: boolean;
  watchEngine: WatchEngineState;
  /** When the hold on the suppressed game ends; null while nothing is suppressed. */
  suppressionHoldUntil: number | null;
  cooldowns: Record<string, number>;
  manualPickChannelId: string | null;
  activeTargetGame: string;
  /** The target after suppression ("" while it is suppressed). */
  targetGame: string;
  /** The game whose channels and drops are shown (keeps a manually stopped one). */
  displayTargetGame: string;
  /** Channels the target's drops are limited to; null: any channel. */
  channelAllowlist: ChannelAllowlist | null;
  targetDrops: EngineTargetDrops;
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
  | { type: "pause" }
  | { type: "resume" }
  | { type: "pickChannel"; channel: ChannelEntry }
  | { type: "returnToAuto" }
  | { type: "setChannelPickerOpen"; open: boolean }
  | { type: "refreshInventory" }
  | { type: "claimNow" };

export const EMPTY_SNAPSHOT: EngineSnapshot = {
  inventory: { status: "idle" },
  inventoryFetchedAt: null,
  inventoryRefreshing: false,
  campaigns: [],
  watching: null,
  watchingSince: null,
  autoSelectEnabled: true,
  watchEngine: { suppressedTargetGame: "", suppressionReason: null, suppressedAt: null },
  suppressionHoldUntil: null,
  cooldowns: {},
  manualPickChannelId: null,
  activeTargetGame: "",
  targetGame: "",
  displayTargetGame: "",
  channelAllowlist: null,
  targetDrops: { totalDrops: 0, claimedDrops: 0, canWatchTarget: false, activeDrop: null },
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
  /** False until the engine sent its first state: until then, nothing is known yet. */
  received: boolean;
  listeners: Set<() => void>;
  noticeHandlers: Set<(notice: EngineNotice) => void>;
  invoke: InvokeFn | null;
  /** Demo mode: commands change the snapshot here instead of going to Rust. */
  local: ((snapshot: EngineSnapshot, command: EngineCommand) => EngineSnapshot) | null;
};

const store: Store = {
  snapshot: EMPTY_SNAPSHOT,
  received: false,
  listeners: new Set(),
  noticeHandlers: new Set(),
  invoke: null,
  local: null,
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
  store.received = true;
  for (const l of store.listeners) l();
}

/** Connects the store to Rust. Called once by `installAppApi`. */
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

/**
 * Demo mode: shows `initial` and applies commands with `apply`, without Rust.
 * Called once, in place of `startEngineStore`.
 */
export function startLocalEngineStore(
  initial: EngineSnapshot,
  apply: (snapshot: EngineSnapshot, command: EngineCommand) => EngineSnapshot,
): void {
  store.local = apply;
  setSnapshot(initial);
}

export function sendEngineCommand(command: EngineCommand): void {
  if (store.local) setSnapshot(store.local(store.snapshot, command));
  else void store.invoke?.("engine_command", { payload: command });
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

/** Whether the engine sent its first state yet. */
export function isSnapshotReceived(): boolean {
  return store.received;
}

export function useSnapshotReceived(): boolean {
  return useSyncExternalStore(subscribeStore, isSnapshotReceived, isSnapshotReceived);
}
