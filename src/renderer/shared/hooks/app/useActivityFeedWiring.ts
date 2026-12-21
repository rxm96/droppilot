import { useEffect, useRef } from "react";
import type {
  AutoSwitchInfo,
  ErrorInfo,
  InventoryItem,
  WatchingState,
} from "@renderer/shared/types";
import { recordActivity } from "@renderer/shared/utils/activityFeed";
import type { ActivityEvent } from "@renderer/shared/utils/activityFeed";

type Params = {
  autoSwitch: AutoSwitchInfo | null;
  inventoryChanges: { added: Set<string> };
  inventoryItems: InventoryItem[];
  lastWatchError: ErrorInfo | null;
  watching: WatchingState;
  ready: boolean;
};

// The first snapshot the engine delivers only sets the baseline: it is state that
// already existed when the window opened, not something that just happened.
// `undefined` as the previous value means "no baseline yet" and never yields an event.

/** Whether this switch was not recorded yet (`lastAt` is the last one seen). */
export function isNewSwitch(
  autoSwitch: AutoSwitchInfo | null,
  lastAt: number | null | undefined,
): autoSwitch is AutoSwitchInfo {
  return lastAt !== undefined && autoSwitch !== null && autoSwitch.at !== lastAt;
}

/** Whether the number of newly added drops rose. */
export function isNewDropsRise(prevSize: number | undefined, currSize: number): boolean {
  return prevSize !== undefined && currSize > prevSize && currSize > 0;
}

/** Whether the error is new or changed. */
export function isNewWatchError(
  prev: ErrorInfo | null | undefined,
  curr: ErrorInfo | null,
): curr is ErrorInfo {
  if (prev === undefined || !curr) return false;
  return !prev || prev.code !== curr.code || prev.message !== curr.message;
}

/** Whether watching just started (nothing before, a channel now). */
export function isWatchStart(prev: WatchingState | undefined, curr: WatchingState): boolean {
  return prev === null && Boolean(curr);
}

// Activity feed wiring (Sources 2-5). Source 1 (drop-claimed) is recorded by
// useDropClaimAlerts. `ready`: the engine delivered its first state (before that
// everything is empty).
export function useActivityFeedWiring({
  autoSwitch,
  inventoryChanges,
  inventoryItems,
  lastWatchError,
  watching,
  ready,
}: Params) {
  // Source 2: Auto-switch — once per `at`. The state keeps the last switch, and the
  // Tauri window gets a new copy of it with every channel update.
  const lastSwitchAtRef = useRef<number | null | undefined>(undefined);
  useEffect(() => {
    if (!ready) return;
    const lastAt = lastSwitchAtRef.current;
    if (lastAt === undefined) lastSwitchAtRef.current = autoSwitch?.at ?? null;
    if (!isNewSwitch(autoSwitch, lastAt)) return;
    lastSwitchAtRef.current = autoSwitch.at;
    recordActivity({
      kind: "auto-switch",
      at: autoSwitch.at,
      fromName: autoSwitch.from?.name ?? "",
      toName: autoSwitch.to?.name ?? "",
      reason: autoSwitch.reason ?? "",
    } as Omit<Extract<ActivityEvent, { kind: "auto-switch" }>, "id">);
  }, [autoSwitch, ready]);

  // Source 3: New drops added — rising-edge detect on added set size
  const prevAddedRef = useRef<Set<string> | undefined>(undefined);
  useEffect(() => {
    if (!ready) return;
    const prevSize = prevAddedRef.current === undefined ? undefined : prevAddedRef.current.size;
    const currSize = inventoryChanges?.added?.size ?? 0;
    prevAddedRef.current = inventoryChanges?.added ?? new Set();
    if (isNewDropsRise(prevSize, currSize)) {
      const firstAddedId = inventoryChanges.added.values().next().value;
      const sample = firstAddedId ? inventoryItems.find((it) => it.id === firstAddedId) : undefined;
      recordActivity({
        kind: "new-drops",
        at: Date.now(),
        count: currSize,
        sampleTitle: sample?.title,
      } as Omit<Extract<ActivityEvent, { kind: "new-drops" }>, "id">);
    }
  }, [inventoryChanges, inventoryItems, ready]);

  // Source 4: Watch error — rising-edge detect (new or changed error)
  const prevWatchErrorRef = useRef<ErrorInfo | null | undefined>(undefined);
  useEffect(() => {
    if (!ready) return;
    const prev = prevWatchErrorRef.current;
    const curr = lastWatchError;
    prevWatchErrorRef.current = curr;
    if (!isNewWatchError(prev, curr)) return;
    recordActivity({
      kind: "watch-error",
      at: Date.now(),
      message: curr.message,
      code: curr.code,
    } as Omit<Extract<ActivityEvent, { kind: "watch-error" }>, "id">);
  }, [lastWatchError, ready]);

  // Source 5: Watch started — null → truthy transition
  const prevWatchingRef = useRef<WatchingState | undefined>(undefined);
  useEffect(() => {
    if (!ready) return;
    const prev = prevWatchingRef.current;
    prevWatchingRef.current = watching;
    if (isWatchStart(prev, watching) && watching) {
      recordActivity({
        kind: "watch-started",
        at: Date.now(),
        channelName: watching.name ?? watching.login ?? "",
        game: watching.game,
      } as Omit<Extract<ActivityEvent, { kind: "watch-started" }>, "id">);
    }
  }, [watching, ready]);
}
