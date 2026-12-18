import type { InventoryItem } from "@renderer/shared/types";

export const isHardWatchingBlockerReason = (reason: string): boolean => {
  if (reason.startsWith("missing_prerequisite_drops:")) return true;
  switch (reason) {
    case "campaign_not_started":
    case "campaign_expired":
    case "preconditions_not_met":
    case "subscription_required":
      return true;
    default:
      return false;
  }
};

export const hasHardWatchingBlockers = (item: InventoryItem): boolean =>
  (item.blockingReasonHints ?? []).some((reason) =>
    typeof reason === "string" ? isHardWatchingBlockerReason(reason.trim()) : false,
  );

const getRequiredMinutes = (item: InventoryItem): number =>
  Math.max(0, Number(item.requiredMinutes) || 0);

const getEarnedMinutes = (item: InventoryItem): number =>
  Math.max(0, Number(item.earnedMinutes) || 0);

/**
 * Whether a not-yet-started ("upcoming": locked, 0 earned minutes) drop may be auto-watched.
 * A drop whose campaign is account-connected (`linked === true`) is always startable — that is
 * how a fresh campaign gets its first watch minutes. Any other upcoming drop needs the explicit
 * "Allow unlinked campaigns" opt-in (`allowUnlinkedUpcoming`).
 *
 * Campaigns that haven't started, expired campaigns and chained drops are NOT handled here:
 * they carry hard watching blockers (`campaign_not_started`, `campaign_expired`,
 * `missing_prerequisite_drops:*`, `preconditions_not_met`) or `blocked`, which `canEarnDrop`
 * rejects before consulting this.
 */
export const isUpcomingDropStartable = (
  item: InventoryItem,
  allowUnlinkedUpcoming = false,
): boolean => allowUnlinkedUpcoming || item.linked === true;

/**
 * Whether watching can still earn minutes toward this drop.
 * `allowUpcoming` is the unlinked opt-in (callers pass `allowUnlinkedGames`); linked upcoming
 * drops are earnable without it — see `isUpcomingDropStartable`.
 */
export const canEarnDrop = (
  item: InventoryItem,
  opts?: { category?: string; allowUpcoming?: boolean },
): boolean => {
  const category =
    opts?.category ??
    (item.status === "progress"
      ? "in-progress"
      : item.status === "locked"
        ? "upcoming"
        : "finished");
  const allowUpcoming = opts?.allowUpcoming === true;
  const required = getRequiredMinutes(item);
  const earned = getEarnedMinutes(item);

  if (item.status === "claimed") return false;
  if (required <= 0) return false;
  if (earned >= required) return false;
  if (item.blocked === true) return false;
  if (item.isClaimable === true) return false;
  if (hasHardWatchingBlockers(item)) return false;

  if (category === "in-progress") return true;
  if (category === "upcoming") return isUpcomingDropStartable(item, allowUpcoming);
  return false;
};
