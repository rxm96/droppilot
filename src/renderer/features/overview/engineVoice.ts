// Engine Voice: the plain-language "why / next" narration of the watch
// engine decision.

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

/**
 * What the "why" box narrates. A user pause wins over the decision: its hold
 * ends after two minutes, and from then on the decision alone would say "ready
 * to watch" while nothing starts until Resume.
 */
export const resolveWhyVoice = (input: {
  autopilot: "running" | "paused" | "off";
  decision: WatchEngineDecision;
  suppressionReason: WatchEngineSuppressionReason | null;
}): { decision: WatchEngineDecision; suppressionReason: WatchEngineSuppressionReason | null } =>
  input.autopilot === "paused"
    ? { decision: "suppressed", suppressionReason: "manual-stop" }
    : { decision: input.decision, suppressionReason: input.suppressionReason };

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
  kind: "cooldown" | "manual-stop";
  game: string;
  until: number | null;
};

/**
 * Which hold, if any, explains what the engine does now. When the engine gives
 * up on a game it clears the target and the game waits out its cooldown
 * (10 or 30 min), so the cooldown list names the game. A stall-stop always
 * comes with a longer cooldown, so only the cooldown is told.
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
}): EngineHold | null => {
  const { decision, suppression } = input;
  if (decision === "suppressed" && suppression?.reason === "manual-stop") {
    return { kind: "manual-stop", game: suppression.game, until: suppression.holdUntil };
  }
  if (decision === "cooldown") {
    const own = input.targetGame.trim();
    const cooled =
      input.activeCooldowns.find((c) => sameGameName(c.game, own)) ?? input.activeCooldowns[0];
    return { kind: "cooldown", game: cooled?.game ?? own, until: cooled?.until ?? null };
  }
  return null;
};

const HOLD_KEY: Record<EngineHold["kind"], string> = {
  cooldown: "overview.hold.cooldown",
  "manual-stop": "overview.hold.manualStop",
};

/** The hero's sentence, e.g. "No stream of X is earning drop minutes right now; DropPilot tries again in 9 min." */
export const narrateHold = (hold: EngineHold, now: number, t: Translator): string => {
  const remainingMs = hold.until === null ? 0 : hold.until - now;
  const time =
    remainingMs > 0
      ? t("overview.hold.minutes", { min: Math.ceil(remainingMs / 60_000) })
      : t("overview.hold.soon");
  return t(HOLD_KEY[hold.kind], { game: hold.game, time });
};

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
