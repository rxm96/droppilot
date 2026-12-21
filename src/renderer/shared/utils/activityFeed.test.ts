import { describe, expect, it } from "vitest";
import { MAX_ACTIVITY, mergeActivity, type ActivityEntry } from "./activityFeed";

const entry = (id: number): ActivityEntry => ({
  id,
  at: id * 1000,
  kind: "new-drops",
  count: id,
  games: [],
});

describe("mergeActivity", () => {
  it("keeps one entry per id, newest first", () => {
    const list = mergeActivity([], [entry(1), entry(3)]);
    expect(mergeActivity(list, [entry(2), entry(3)]).map((e) => e.id)).toEqual([3, 2, 1]);
  });

  it("an entry that arrives twice (event, then load) replaces itself", () => {
    const updated = { ...entry(1), count: 9 };
    expect(mergeActivity([entry(1)], [updated])).toEqual([updated]);
  });

  it("is capped like the list in Rust", () => {
    const many = Array.from({ length: MAX_ACTIVITY + 3 }, (_, i) => entry(i + 1));
    const merged = mergeActivity([], many);
    expect(merged).toHaveLength(MAX_ACTIVITY);
    expect(merged[0].id).toBe(MAX_ACTIVITY + 3);
  });
});
