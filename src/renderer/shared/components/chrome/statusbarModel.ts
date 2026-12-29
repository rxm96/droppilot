// The statusbar's three left items as data. Pure, no React.

import type { AutopilotState } from "@renderer/features/overview/overviewModel";
import type { WatchEngineDecision } from "@renderer/features/overview/engineVoice";
import type { StatusbarTone } from "./Statusbar";

export type StatusbarEngine = { key: string; tone: StatusbarTone };

/**
 * "engine: …": starting while the first data loads; a user pause wins over the
 * decision-derived label, so the statusbar turns amber together with the chip.
 * "paused" is the user's pause only; a break the engine takes is "on hold".
 */
export function resolveStatusbarEngine(input: {
  autopilotState: AutopilotState;
  decision: WatchEngineDecision;
  loading: boolean;
}): StatusbarEngine {
  const d = input.decision;
  const watching = d === "watching-progress" || d === "watching-recover";
  if (input.autopilotState === "paused") return { key: "statusbar.engine.paused", tone: "warn" };
  if (input.loading && !watching) return { key: "statusbar.engine.starting", tone: "dim" };
  if (watching) return { key: "statusbar.engine.running", tone: "ok" };
  if (d === "watching-no-farmable" || d === "watching-no-watchable")
    return { key: "statusbar.engine.standby", tone: "dim" };
  if (d === "suppressed") return { key: "statusbar.engine.hold", tone: "warn" };
  if (d === "cooldown") return { key: "statusbar.engine.hold", tone: "dim" };
  return { key: "statusbar.engine.idle", tone: "dim" };
}

export type StatusbarDrops =
  { kind: "loading" } | { kind: "count"; game: string; claimed: number; total: number };

/**
 * "VALORANT · 1/4 drops": the count is about the shown game only, so the game
 * is named. Null without a game or drops: "0/0" would contradict the drops view.
 */
export function resolveStatusbarDrops(input: {
  loading: boolean;
  game: string;
  claimed: number;
  total: number;
}): StatusbarDrops | null {
  if (input.loading) return { kind: "loading" };
  const game = input.game.trim();
  if (!game || input.total <= 0) return null;
  return { kind: "count", game, claimed: input.claimed, total: input.total };
}

export type StatusbarSync = {
  /** Last time Twitch answered (watch ping or drop check); null: never yet. */
  at: number | null;
  /** Twitch did not answer the last drop check or watch ping. */
  warn: boolean;
};

/** "last sync · …": the newer of the last watch ping and the last drop check. */
export function resolveStatusbarSync(input: {
  lastWatchOk: number;
  inventoryFetchedAt: number | null;
  inventoryFailed: boolean;
  watchFailed: boolean;
}): StatusbarSync {
  return {
    at: Math.max(input.lastWatchOk, input.inventoryFetchedAt ?? 0) || null,
    warn: input.inventoryFailed || input.watchFailed,
  };
}
