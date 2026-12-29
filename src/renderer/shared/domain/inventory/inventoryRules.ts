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
 * Fully watched, but Twitch hands the reward out only once the game account is linked
 * (the engine's `needs_account_link`): a claim is answered as fine and claims nothing.
 * Badge and emote drops need no link and stay claimable.
 */
export const isWatchedDropWaitingForLink = (item: InventoryItem): boolean => {
  const required = getRequiredMinutes(item);
  return (
    item.status !== "claimed" &&
    item.isClaimable !== true &&
    required > 0 &&
    getEarnedMinutes(item) >= required &&
    (item.linked === false || (item.blockingReasonHints ?? []).includes("account_not_linked"))
  );
};

/**
 * Whether watching can still earn minutes toward this drop. `category` is the drop's
 * `getCategory`, which has already sorted out unlinked campaigns ("not-linked" unless a
 * setting allows them): a drop that was never watched ("upcoming") is as earnable as a
 * started one.
 *
 * Campaigns that haven't started, expired campaigns and chained drops carry hard watching
 * blockers (`campaign_not_started`, `campaign_expired`, `missing_prerequisite_drops:*`,
 * `preconditions_not_met`) or `blocked`, and are rejected whatever the category.
 */
export const canEarnDrop = (item: InventoryItem, category: string): boolean => {
  const required = getRequiredMinutes(item);
  const earned = getEarnedMinutes(item);

  if (item.status === "claimed") return false;
  if (required <= 0) return false;
  if (earned >= required) return false;
  if (item.blocked === true) return false;
  if (item.isClaimable === true) return false;
  if (hasHardWatchingBlockers(item)) return false;

  return category === "in-progress" || category === "upcoming";
};
