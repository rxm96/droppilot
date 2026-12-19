import type { InventoryItem } from "@renderer/shared/types";

export function getCategory(
  item: InventoryItem,
  isLinked: boolean,
  allowUnlinkedBadgeEmotes = false,
  allowUnlinkedGames = false,
): "in-progress" | "upcoming" | "finished" | "not-linked" | "expired" | "excluded" {
  const now = Date.now();
  const allowUnlinked =
    allowUnlinkedGames || (allowUnlinkedBadgeEmotes && item.campaignHasBadgeOrEmote === true);
  if (!isLinked) return "not-linked";
  if (item.linked === false && !allowUnlinked) return "not-linked";
  if (item.status === "claimed") return "finished";
  const campaignStatus = (item.campaignStatus ?? "").toUpperCase();
  const endsAt = item.endsAt ? Date.parse(item.endsAt) : undefined;
  if (campaignStatus === "EXPIRED" || (endsAt && endsAt < now)) return "expired";
  switch (item.status) {
    case "progress":
      return "in-progress";
    case "locked":
    default:
      return "upcoming";
  }
}
