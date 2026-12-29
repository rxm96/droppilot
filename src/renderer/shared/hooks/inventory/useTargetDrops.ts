import { useMemo, useState } from "react";
import { useInterval } from "@renderer/shared/hooks/useInterval";
import type {
  EngineActiveDrop,
  EngineTargetDrops,
  WatchStallTracker,
} from "@renderer/shared/platform/engineStore";

/** The engine's active drop with the minutes watched since its anchor. */
export type ActiveDropInfo = EngineActiveDrop & {
  /** `earnedMinutes` plus the minutes watched since the anchor. */
  virtualEarned: number;
  remainingMinutes: number;
  /** When the drop is full; null while it gains nothing live. */
  eta: number | null;
};

export type TargetDropsResult = {
  totalDrops: number;
  claimedDrops: number;
  activeDropInfo: ActiveDropInfo | null;
  canWatchTarget: boolean;
  /** Twitch credits no minutes for the active drop right now (isDropStalled). */
  stalled: boolean;
};

/**
 * Without a credited minute for this long the engine stops trusting the watch
 * session and starts a new one (`SESSION_RENEW_MS` in `engine/timers.rs`).
 */
export const STALL_DISTRUST_MS = 4 * 60_000;

/**
 * Twitch is not counting: stall recovery has started, or the last credited
 * minute is older than the engine's own limit. Minutes by the clock would then
 * be invented ones.
 */
export function isDropStalled(
  tracker: Pick<WatchStallTracker, "lastProgressAt" | "recoveryCount"> | null,
  now: number,
): boolean {
  if (!tracker) return false;
  return tracker.recoveryCount > 0 || now - tracker.lastProgressAt > STALL_DISTRUST_MS;
}

/**
 * Adds what moves with the clock to the engine's active drop. Which drop is
 * active is the engine's decision (`engine/target.rs`); it does this same math
 * for its own timing (drop ending soon alert, claim probe).
 *
 * While stalled only what Twitch credited counts: no added minutes, no ETA.
 */
export function liveActiveDrop(
  drop: EngineActiveDrop,
  now: number,
  stalled: boolean = false,
): ActiveDropInfo {
  const anchor = stalled ? null : drop.progressAnchorAt;
  // Minutes watched since the anchor; they count until the drop is full.
  const liveMinutes = anchor ? Math.max(0, (now - anchor) / 60_000) : 0;
  const virtualEarned = Math.min(drop.requiredMinutes, drop.earnedMinutes + liveMinutes);
  const remainingMinutes = Math.max(0, drop.requiredMinutes - virtualEarned);
  return {
    ...drop,
    virtualEarned,
    remainingMinutes,
    eta: anchor && remainingMinutes > 0 ? now + remainingMinutes * 60_000 : null,
  };
}

/**
 * The target's drops as the engine sees them, with the active drop's live
 * minutes. `stallTracker` is the watched stream's tracker (null: not watching).
 */
export function useTargetDrops(
  { totalDrops, claimedDrops, canWatchTarget, activeDrop }: EngineTargetDrops,
  stallTracker: WatchStallTracker | null,
): TargetDropsResult {
  // Tick every second while the active drop gains minutes or is watched for a
  // stall, so progress, ETA and the stall limit stay live between the engine's
  // updates. Otherwise nothing moves.
  const isLive = Boolean(activeDrop && (activeDrop.progressAnchorAt || stallTracker));
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  useInterval(() => setNowMs(Date.now()), 1000, isLive);
  const stalled = Boolean(activeDrop) && isDropStalled(stallTracker, nowMs);
  const activeDropInfo = useMemo(
    () => (activeDrop ? liveActiveDrop(activeDrop, nowMs, stalled) : null),
    [activeDrop, nowMs, stalled],
  );
  return { totalDrops, claimedDrops, activeDropInfo, canWatchTarget, stalled };
}
