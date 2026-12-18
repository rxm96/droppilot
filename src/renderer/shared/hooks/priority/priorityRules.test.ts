import { describe, expect, it } from "vitest";
import type { InventoryItem } from "@renderer/shared/types";
import {
  computeFallbackOrder,
  normalizePriorityGames,
  resolvePriorityGameNames,
  type WithCategory,
} from "./priorityRules";

const makeItem = (overrides: Partial<InventoryItem> = {}): InventoryItem => ({
  id: "drop-1",
  game: "Game",
  title: "Drop 1",
  requiredMinutes: 60,
  earnedMinutes: 0,
  status: "locked",
  ...overrides,
});

describe("priority orchestration helpers", () => {
  it("normalizes priority games by trimming and de-duplicating", () => {
    const result = normalizePriorityGames(["  A ", "A", "", " B ", "B"]);
    expect(result).toEqual(["A", "B"]);
  });

  it("computes fallback order from actionable drops", () => {
    const withCategories: WithCategory[] = [
      { item: makeItem({ id: "a1", game: "A" }), category: "in-progress" },
      { item: makeItem({ id: "b1", game: "B" }), category: "upcoming" },
      { item: makeItem({ id: "a2", game: "A" }), category: "upcoming" },
      { item: makeItem({ id: "c1", game: "C" }), category: "finished" },
    ];
    expect(computeFallbackOrder(withCategories)).toEqual(["A"]);
  });

  it("includes upcoming games in fallback when allowed", () => {
    const withCategories: WithCategory[] = [
      { item: makeItem({ id: "a1", game: "A" }), category: "in-progress" },
      { item: makeItem({ id: "b1", game: "B", status: "locked" }), category: "upcoming" },
    ];
    expect(computeFallbackOrder(withCategories, { allowUpcoming: true })).toEqual(["A", "B"]);
  });
});

describe("fresh linked campaigns (default settings, no unlinked opt-in)", () => {
  // Active, account-connected campaign the user never watched: locked, 0 minutes, no blockers.
  const fresh = (id: string, game: string, overrides: Partial<InventoryItem> = {}) =>
    makeItem({ id, game, status: "locked", earnedMinutes: 0, linked: true, ...overrides });
  const started = (id: string, game: string) =>
    makeItem({ id, game, status: "progress", earnedMinutes: 20, linked: true });

  it("ranks games with progress ahead of fresh ones in the fallback order", () => {
    const withCategories: WithCategory[] = [
      { item: fresh("f1", "Fresh"), category: "upcoming" },
      { item: started("s1", "Started"), category: "in-progress" },
      { item: fresh("z1", "Fresh2"), category: "upcoming" },
    ];
    expect(computeFallbackOrder(withCategories)).toEqual(["Started", "Fresh", "Fresh2"]);
  });
});

describe("priority game name matching", () => {
  const items = [makeItem({ id: "v1", game: "VALORANT", status: "progress", earnedMinutes: 5 })];

  it("resolves typed names to the inventory spelling and de-duplicates them", () => {
    expect(resolvePriorityGameNames([" valorant ", "VALORANT", "Other"], items)).toEqual([
      "VALORANT",
      "Other",
    ]);
  });
});
