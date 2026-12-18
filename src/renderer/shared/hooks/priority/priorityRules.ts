import { canEarnDrop } from "@renderer/shared/domain/inventory";
import { sameGameName } from "@renderer/shared/domain/gameName";
import type { InventoryItem } from "@renderer/shared/types";

export type WithCategory = { item: InventoryItem; category: string };

const isActionableInventoryItem = (
  item: InventoryItem,
  category: string,
  allowUpcoming = false,
): boolean => canEarnDrop(item, { category, allowUpcoming });

/**
 * Stable partition: games that already have watch progress come before games whose drops
 * are all fresh (0 minutes). Since linked fresh campaigns are watch targets too, this keeps
 * auto-selection finishing what it started instead of hopping to whichever new campaign
 * happens to come first in inventory order. Only used for games the user did NOT rank.
 */
export const preferStartedGames = (games: string[], startedGames: Set<string>): string[] => [
  ...games.filter((game) => startedGames.has(game)),
  ...games.filter((game) => !startedGames.has(game)),
];

export const computeFallbackOrder = (
  withCategories: WithCategory[],
  opts?: { allowUpcoming?: boolean },
): string[] => {
  const allowUpcoming = opts?.allowUpcoming === true;
  const seen = new Set<string>();
  const order: string[] = [];
  const startedGames = new Set<string>();
  for (const { item, category } of withCategories) {
    if (!isActionableInventoryItem(item, category, allowUpcoming)) continue;
    const game = item.game;
    if (!game) continue;
    if (category === "in-progress") startedGames.add(game);
    if (seen.has(game)) continue;
    seen.add(game);
    order.push(game);
  }
  return preferStartedGames(order, startedGames);
};

export const normalizePriorityGames = (priorityGames: string[]): string[] => {
  const seen = new Set<string>();
  const order: string[] = [];
  for (const game of priorityGames) {
    const normalized = game.trim();
    if (!normalized || seen.has(normalized)) continue;
    seen.add(normalized);
    order.push(normalized);
  }
  return order;
};

/**
 * Maps the user's typed priority names onto the inventory's spelling (case and
 * surrounding whitespace ignored), then trims and de-duplicates. Downstream
 * code — channel lookup included — then sees the canonical Twitch name.
 */
export const resolvePriorityGameNames = (
  priorityGames: string[],
  inventoryItems: InventoryItem[],
): string[] => {
  const knownGames = Array.from(new Set(inventoryItems.map((item) => item.game)));
  return normalizePriorityGames(
    priorityGames.map((game) => knownGames.find((known) => sameGameName(known, game)) ?? game),
  );
};
