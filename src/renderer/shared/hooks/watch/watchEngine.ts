/**
 * The engine's target suppression (`src-tauri/src/engine/watch_engine.rs`).
 * - `suppressedTargetGame`: game hidden from automation/UI target selection.
 * - `suppressionReason`: why it is suppressed.
 * - `suppressedAt`: when; the engine counts the hold from here and sends its end
 *   as `suppressionHoldUntil`.
 */
export type WatchEngineState = {
  suppressedTargetGame: string;
  suppressionReason: "manual-stop" | "stall-stop" | null;
  suppressedAt: number | null;
};
