import type { InventoryItem } from "@renderer/shared/types";

export type InventoryChangeSet = {
  added: Set<string>;
  updated: Set<string>;
};

export const deriveInventoryChanges = (
  previousItems: InventoryItem[],
  nextItems: InventoryItem[],
): InventoryChangeSet => {
  const previousById = new Map(previousItems.map((item) => [item.id, item]));
  const added = new Set<string>();
  const updated = new Set<string>();
  for (const item of nextItems) {
    const prev = previousById.get(item.id);
    if (!prev) {
      added.add(item.id);
      continue;
    }
    if (prev.earnedMinutes !== item.earnedMinutes || prev.status !== item.status) {
      updated.add(item.id);
    }
  }
  return { added, updated };
};
