import { describe, expect, it } from "vitest";
import type { InventoryItem } from "@renderer/shared/types";
import { deriveInventoryChanges } from "./inventoryFetchState";

const makeItem = (overrides: Partial<InventoryItem> = {}): InventoryItem => ({
  id: "drop-1",
  game: "Game",
  title: "Drop 1",
  requiredMinutes: 60,
  earnedMinutes: 10,
  status: "progress",
  ...overrides,
});

describe("deriveInventoryChanges", () => {
  it("detects added and changed items", () => {
    const previous = [makeItem({ id: "a", earnedMinutes: 10, status: "progress" })];
    const next = [
      makeItem({ id: "a", earnedMinutes: 12, status: "progress" }),
      makeItem({ id: "b", earnedMinutes: 0, status: "locked" }),
    ];
    const changes = deriveInventoryChanges(previous, next);
    expect(Array.from(changes.added)).toEqual(["b"]);
    expect(Array.from(changes.updated)).toEqual(["a"]);
  });
});
