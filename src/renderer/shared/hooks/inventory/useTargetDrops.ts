import { useMemo, useState } from "react";
import { useInterval } from "@renderer/shared/hooks/useInterval";
import type { EngineActiveDrop, EngineTargetDrops } from "@renderer/shared/platform/engineStore";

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
};

/**
 * Adds what moves with the clock to the engine's active drop. Which drop is
 * active is the engine's decision (`engine/target.rs`); it does this same math
 * for its own timing (drop ending soon alert, claim probe).
 */
export function liveActiveDrop(drop: EngineActiveDrop, now: number): ActiveDropInfo {
  const anchor = drop.progressAnchorAt;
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

/** The target's drops as the engine sees them, with the active drop's live minutes. */
export function useTargetDrops({
  totalDrops,
  claimedDrops,
  canWatchTarget,
  activeDrop,
}: EngineTargetDrops): TargetDropsResult {
  // Tick every second while the active drop gains minutes, so its progress and
  // ETA stay live between the engine's updates. Otherwise nothing moves.
  const isLive = Boolean(activeDrop?.progressAnchorAt);
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  useInterval(() => setNowMs(Date.now()), 1000, isLive);
  const activeDropInfo = useMemo(
    () => (activeDrop ? liveActiveDrop(activeDrop, nowMs) : null),
    [activeDrop, nowMs],
  );
  return { totalDrops, claimedDrops, activeDropInfo, canWatchTarget };
}
