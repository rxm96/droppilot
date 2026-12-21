// Engine Voice: the plain-language "why / next" narration of the watch
// engine decision (moved from the removed Control view, content unchanged).

import { sameGameName } from "@renderer/shared/domain/gameName";

export type WatchEngineDecision =
  | "no-target"
  | "suppressed"
  | "cooldown"
  | "watching-progress"
  | "watching-recover"
  | "watching-no-farmable"
  | "watching-no-watchable"
  | "idle-loading-channels"
  | "idle-no-channels"
  | "idle-ready"
  | "idle-no-watchable-drops";

export type WatchEngineSuppressionReason = "manual-stop" | "stall-stop";

export type WatchEngineTone = "ok" | "warn" | "neutral" | "hold";

export type Translator = (key: string, vars?: Record<string, string | number>) => string;

/** Map decision to UI tone (drives status indicator color). */
export const watchEngineTone = (decision: WatchEngineDecision): WatchEngineTone => {
  switch (decision) {
    case "watching-progress":
    case "idle-ready":
      return "ok";
    case "suppressed":
    case "cooldown":
      return "hold";
    case "idle-loading-channels":
    case "no-target":
      return "neutral";
    default:
      return "warn";
  }
};

export const mapWatchEngineDecisionLabel = (
  decision: WatchEngineDecision,
  suppressionReason: WatchEngineSuppressionReason | null,
  t: Translator,
): string => {
  switch (decision) {
    case "no-target":
      return t("control.watchEngineDecision.noTarget");
    case "suppressed":
      if (suppressionReason === "manual-stop") {
        return t("control.watchEngineDecision.suppressedManualStop");
      }
      return t("control.watchEngineDecision.suppressed");
    case "cooldown":
      return t("control.watchEngineDecision.cooldown");
    case "watching-progress":
      return t("control.watchEngineDecision.watchingProgress");
    case "watching-recover":
      return t("control.watchEngineDecision.watchingRecover");
    case "watching-no-farmable":
      return t("control.watchEngineDecision.watchingNoFarmable");
    case "watching-no-watchable":
      return t("control.watchEngineDecision.watchingNoWatchable");
    case "idle-loading-channels":
      return t("control.watchEngineDecision.idleLoadingChannels");
    case "idle-no-channels":
      return t("control.watchEngineDecision.idleNoChannels");
    case "idle-ready":
      return t("control.watchEngineDecision.idleReady");
    case "idle-no-watchable-drops":
      return t("control.watchEngineDecision.idleNoWatchableDrops");
    default:
      return decision;
  }
};

export const mapWatchEngineDecisionDetails = (
  decision: WatchEngineDecision,
  suppressionReason: WatchEngineSuppressionReason | null,
  t: Translator,
): { why: string; next: string } => {
  switch (decision) {
    case "no-target":
      return {
        why: t("control.watchEngineWhy.noTarget"),
        next: t("control.watchEngineNext.noTarget"),
      };
    case "suppressed":
      if (suppressionReason === "manual-stop") {
        return {
          why: t("control.watchEngineWhy.suppressedManualStop"),
          next: t("control.watchEngineNext.suppressedManualStop"),
        };
      }
      return {
        why: t("control.watchEngineWhy.suppressed"),
        next: t("control.watchEngineNext.suppressed"),
      };
    case "cooldown":
      return {
        why: t("control.watchEngineWhy.cooldown"),
        next: t("control.watchEngineNext.cooldown"),
      };
    case "watching-progress":
      return {
        why: t("control.watchEngineWhy.watchingProgress"),
        next: t("control.watchEngineNext.watchingProgress"),
      };
    case "watching-recover":
      return {
        why: t("control.watchEngineWhy.watchingRecover"),
        next: t("control.watchEngineNext.watchingRecover"),
      };
    case "watching-no-farmable":
      return {
        why: t("control.watchEngineWhy.watchingNoFarmable"),
        next: t("control.watchEngineNext.watchingNoFarmable"),
      };
    case "watching-no-watchable":
      return {
        why: t("control.watchEngineWhy.watchingNoWatchable"),
        next: t("control.watchEngineNext.watchingNoWatchable"),
      };
    case "idle-loading-channels":
      return {
        why: t("control.watchEngineWhy.idleLoadingChannels"),
        next: t("control.watchEngineNext.idleLoadingChannels"),
      };
    case "idle-no-channels":
      return {
        why: t("control.watchEngineWhy.idleNoChannels"),
        next: t("control.watchEngineNext.idleNoChannels"),
      };
    case "idle-ready":
      return {
        why: t("control.watchEngineWhy.idleReady"),
        next: t("control.watchEngineNext.idleReady"),
      };
    case "idle-no-watchable-drops":
      return {
        why: t("control.watchEngineWhy.idleNoWatchableDrops"),
        next: t("control.watchEngineNext.idleNoWatchableDrops"),
      };
    default:
      return { why: decision, next: decision };
  }
};

/** Why the engine holds a game back, and until when (null: unknown). */
export type EngineHold = {
  kind: WatchEngineSuppressionReason | "cooldown";
  game: string;
  until: number | null;
};

/**
 * Which hold, if any, explains what the engine does now. After a stall-stop
 * the 1 min suppression ends first; the game's cooldown (10 or 30 min, set at
 * the same time) decides when it is tried again, so the later end counts.
 * While paused a manual-stop decides nothing, so it is no hold then.
 */
export const resolveEngineHold = (input: {
  decision: WatchEngineDecision;
  suppression: {
    game: string;
    reason: WatchEngineSuppressionReason;
    holdUntil: number | null;
  } | null;
  activeCooldowns: Array<{ game: string; until: number }>;
  targetGame: string;
  paused: boolean;
}): EngineHold | null => {
  const cooldownUntil = (game: string) =>
    input.activeCooldowns.find((c) => sameGameName(c.game, game))?.until ?? null;
  const { decision, suppression } = input;
  if (decision === "suppressed" && suppression) {
    if (suppression.reason === "manual-stop") {
      return input.paused
        ? null
        : { kind: "manual-stop", game: suppression.game, until: suppression.holdUntil };
    }
    const ends = [cooldownUntil(suppression.game), suppression.holdUntil].filter(
      (v): v is number => v !== null,
    );
    return {
      kind: "stall-stop",
      game: suppression.game,
      until: ends.length > 0 ? Math.max(...ends) : null,
    };
  }
  if (decision === "cooldown") {
    const game = input.targetGame.trim();
    return {
      kind: "cooldown",
      game,
      until: cooldownUntil(game) ?? input.activeCooldowns[0]?.until ?? null,
    };
  }
  return null;
};

const HOLD_KEY: Record<EngineHold["kind"], string> = {
  "stall-stop": "overview.hold.stallStop",
  cooldown: "overview.hold.cooldown",
  "manual-stop": "overview.hold.manualStop",
};

const holdTime = (hold: EngineHold, now: number, t: Translator): string => {
  const remainingMs = hold.until === null ? 0 : hold.until - now;
  return remainingMs > 0
    ? t("overview.hold.minutes", { min: Math.ceil(remainingMs / 60_000) })
    : t("overview.hold.soon");
};

/** The hero's sentence: "DropPilot left X because no minutes counted; it tries again in 9 min." */
export const narrateHold = (hold: EngineHold, now: number, t: Translator): string =>
  t(HOLD_KEY[hold.kind], { game: hold.game, time: holdTime(hold, now, t) });

/** The "next" line under the hero, without repeating the cause: "DropPilot tries X again in 9 min." */
export const narrateHoldNext = (hold: EngineHold, now: number, t: Translator): string =>
  t("overview.hold.next", { game: hold.game, time: holdTime(hold, now, t) });

/** Plain-language text for a drop blocking hint (plan table tooltips). */
export const formatBlockingReason = (reason: string | undefined, t: Translator): string => {
  if (!reason) return t("inventory.blockReason.unknown");
  if (reason.startsWith("missing_prerequisite_drops:")) {
    const ids = reason.slice("missing_prerequisite_drops:".length).trim();
    return t("inventory.blockReason.missingPrerequisites", { ids: ids || "?" });
  }
  switch (reason) {
    case "account_not_linked":
      return t("inventory.blockReason.accountNotLinked");
    case "campaign_not_started":
      return t("inventory.blockReason.campaignNotStarted");
    case "campaign_expired":
      return t("inventory.blockReason.campaignExpired");
    case "campaign_allow_disabled":
      return t("inventory.blockReason.campaignNotEligible");
    case "preconditions_not_met":
      return t("inventory.blockReason.preconditionsNotMet");
    case "subscription_required":
      return t("inventory.blockReason.subscriptionRequired");
    case "missing_drop_instance_id":
      return t("inventory.blockReason.missingDropInstance");
    case "claim_window_closed":
      return t("inventory.blockReason.claimWindowClosed");
    default:
      return t("inventory.blockReason.unknown");
  }
};
