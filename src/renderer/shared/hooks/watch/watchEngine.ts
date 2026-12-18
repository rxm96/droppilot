/**
 * Reducer state for target suppression.
 * - `suppressedTargetGame`: game hidden from automation/UI target selection.
 * - `suppressionReason`: why it is suppressed.
 * - `suppressedAt`: timestamp used for stall-stop hold behavior.
 */
export type WatchEngineState = {
  suppressedTargetGame: string;
  suppressionReason: "manual-stop" | "stall-stop" | null;
  suppressedAt: number | null;
};

/**
 * Minimum hold window for stall suppression.
 * During this window the stalled game cannot be reintroduced.
 */
export const STALL_STOP_SUPPRESSION_HOLD_MS = 60_000;

/**
 * Hold window for manual-stop suppression.
 * Prevents immediate bounce-back after a manual stop, but allows
 * re-targeting the same game once the window expires (e.g. when a new
 * campaign appears via inventory refresh while the app is idle).
 */
export const MANUAL_STOP_SUPPRESSION_HOLD_MS = 120_000;

const normalize = (value: string | null | undefined): string => String(value ?? "").trim();

export const selectIsTargetSuppressed = (
  state: WatchEngineState,
  activeTargetGame: string,
): boolean => {
  const target = normalize(activeTargetGame);
  return Boolean(state.suppressedTargetGame && target && state.suppressedTargetGame === target);
};

export const selectVisibleTargetGame = (
  state: WatchEngineState,
  activeTargetGame: string,
): string => {
  // Hidden target is represented as an empty string for downstream hooks/components.
  return selectIsTargetSuppressed(state, activeTargetGame) ? "" : normalize(activeTargetGame);
};
