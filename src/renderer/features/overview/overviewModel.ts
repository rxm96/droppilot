// Pure view-model helpers for the merged overview (UI polish phase 2).
// No React imports.

import type { CampaignSummary, InventoryItem } from "@renderer/shared/types";
import { sameGameName } from "@renderer/shared/domain/gameName";
import { isWatchedDropWaitingForLink } from "@renderer/shared/domain/inventory/inventoryRules";
import { formatMinutesLeft } from "@renderer/features/inventory/dropDetails";

/** The autopilot chip's three states. */
export type AutopilotState = "running" | "paused" | "off";

/**
 * Running = a channel is watched, or auto-select may pick one. Paused = the
 * user stopped it (or auto-select is switched off) and nothing is watched.
 * Off = watching is not possible at all (signed out).
 */
export function resolveAutopilotState(input: {
  allowWatching: boolean;
  watching: boolean;
  autoSelectEnabled: boolean;
}): AutopilotState {
  if (!input.allowWatching) return "off";
  if (input.watching || input.autoSelectEnabled) return "running";
  return "paused";
}

export type HeroState =
  | "loading"
  | "earning"
  | "paused"
  | "off"
  | "watching-no-drop"
  | "idle-hold"
  | "idle-drops-failed"
  | "idle-no-target"
  | "idle-nothing-to-farm"
  | "idle-no-channels"
  | "idle-channels-error"
  | "idle-starting";

/** What the hero card is about right now. */
export function resolveHeroState(input: {
  autopilot: AutopilotState;
  watching: boolean;
  hasActiveDrop: boolean;
  activeGame: string;
  channelsCount: number;
  channelsLoading: boolean;
  /**
   * The last channel fetch failed. A transient error keeps the previous list
   * (channelsAfterFetchFailure), so this can be true with channels present.
   */
  channelsFailed: boolean;
  /** The target game has a drop watching can earn (useTargetDrops). */
  canWatchTarget: boolean;
  /** The session or the first drops are still loading (resolveInventoryPhase). */
  loading: boolean;
  /**
   * The engine holds a game back (resolveEngineHold). After a stall-stop the
   * target is empty, so without this the hero would say "no game has drops".
   */
  holding: boolean;
  /**
   * The drops never loaded (resolveTwitchNotice "failed"): nothing is known, so
   * "nothing to farm" would be a guess. The engine tries again by itself.
   */
  dropsFailed: boolean;
}): HeroState {
  // Nothing is known yet: never claim "nothing to farm" or "signed out".
  if (input.loading && !input.watching && input.autopilot !== "paused") return "loading";
  if (input.autopilot === "off") return "off";
  if (input.autopilot === "paused") return "paused";
  if (input.watching) return input.hasActiveDrop ? "earning" : "watching-no-drop";
  if (input.holding) return "idle-hold";
  if (input.dropsFailed) return "idle-drops-failed";
  if (!input.activeGame.trim()) return "idle-no-target";
  // Channels are not fetched for a target with nothing watchable.
  if (!input.canWatchTarget) return "idle-nothing-to-farm";
  if (input.channelsFailed) return "idle-channels-error";
  if (!input.channelsLoading && input.channelsCount === 0) return "idle-no-channels";
  return "idle-starting";
}

/**
 * Which sentence the hero headline says. The clock ("ready around 06:13") is a
 * best case, so it shows only while minutes are being earned with a known ETA.
 * A stall recovery means minutes stopped counting: no clock then. Paused and
 * idle show durations only.
 */
export type HeroHeadline = "ready-around" | "being-earned" | "recovering" | "paused" | "title";

export function resolveHeroHeadline(input: {
  state: HeroState;
  /** The stall tracker has started recovery: minutes stopped counting. */
  recovering: boolean;
  /** The active drop has a live ETA. */
  hasEta: boolean;
  /** There is an active drop to name. */
  hasDrop: boolean;
}): HeroHeadline {
  if (!input.hasDrop) return "title";
  if (input.state === "paused") return "paused";
  if (input.state !== "earning") return "title";
  if (input.recovering) return "recovering";
  return input.hasEta ? "ready-around" : "being-earned";
}

/**
 * The hero's big figure as text: minutes under an hour ("40 min left"), from
 * an hour up the plan's span ("1h 40m left"), so both say it the same way.
 */
export function heroTimeLeft(minutes: number): {
  key: "overview.hero.minLeft" | "overview.hero.timeLeft";
  vars: Record<string, string | number>;
} {
  return minutes < 60
    ? { key: "overview.hero.minLeft", vars: { min: minutes } }
    : { key: "overview.hero.timeLeft", vars: { time: formatMinutesLeft(minutes) } };
}

export type NeedsYouItem =
  | { kind: "session-expired" }
  | { kind: "claim"; count: number }
  | { kind: "link"; game: string; dropTitle: string; moreCount: number; linkUrl?: string };

const isExpired = (item: InventoryItem, now: number): boolean => {
  if ((item.blockingReasonHints ?? []).includes("campaign_expired")) return true;
  const endsAt = item.endsAt ? Date.parse(item.endsAt) : Number.NaN;
  return Number.isFinite(endsAt) && endsAt < now;
};

const needsAccountLink = (item: InventoryItem): boolean =>
  item.linked === false || (item.blockingReasonHints ?? []).includes("account_not_linked");

/**
 * Things only the user can fix, in order: an expired session, drops waiting to
 * be claimed, and ranked games whose drops need an account link (one item per
 * game). Unranked games are left out: the user never asked for them. With
 * "allow unlinked campaigns" on, the link items are skipped, like the drops
 * view's link banner. With the badge and emote setting on, the drops of those
 * campaigns are skipped: they are farmed without a link. A fully watched drop
 * that waits for the link is listed whatever the settings: Twitch hands it out
 * only once the account is linked.
 */
export function buildNeedsYouItems(input: {
  authExpired: boolean;
  items: InventoryItem[];
  /** The user's ranked games (resolvePriorityGameNames). */
  rankedGames: string[];
  campaigns: CampaignSummary[];
  allowUnlinkedGames: boolean;
  allowUnlinkedBadgeEmotes: boolean;
  now: number;
}): NeedsYouItem[] {
  const out: NeedsYouItem[] = [];
  if (input.authExpired) out.push({ kind: "session-expired" });

  const claimable = input.items.filter((i) => i.status !== "claimed" && i.isClaimable === true);
  if (claimable.length > 0) out.push({ kind: "claim", count: claimable.length });

  const farmedUnlinked = (i: InventoryItem): boolean =>
    input.allowUnlinkedGames ||
    (input.allowUnlinkedBadgeEmotes && i.campaignHasBadgeOrEmote === true);
  for (const ranked of input.rankedGames) {
    const drops = input.items.filter(
      (i) =>
        sameGameName(i.game, ranked) &&
        i.status !== "claimed" &&
        !isExpired(i, input.now) &&
        needsAccountLink(i) &&
        (isWatchedDropWaitingForLink(i) || !farmedUnlinked(i)),
    );
    if (drops.length === 0) continue;
    const first = drops[0];
    const linkUrl = drops
      .map((d) => input.campaigns.find((c) => c.id === d.campaignId)?.accountLinkUrl)
      .find((url): url is string => typeof url === "string" && url.trim().length > 0);
    out.push({
      kind: "link",
      game: first.game,
      dropTitle: first.title,
      moreCount: drops.length - 1,
      ...(linkUrl ? { linkUrl } : {}),
    });
  }
  return out;
}

/** Two-letter avatar initials for a channel name ("AgentZero" → "AZ"). */
export function channelInitials(name: string): string {
  const words = name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return (words[0][0] + words[1][0]).toUpperCase();
}
