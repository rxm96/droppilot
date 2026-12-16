import { describe, expect, it } from "vitest";
import { leadingGroups } from "./progressiveGroups";

const group = (id: string, rows: number) => ({ id, rows: Array.from({ length: rows }) });

describe("leadingGroups", () => {
  const groups = [group("a", 3), group("b", 10), group("c", 1), group("d", 5)];
  const ids = (rows: number) => leadingGroups(groups, rows).map((g) => g.id);

  it("takes whole groups until there are enough rows", () => {
    expect(ids(3)).toEqual(["a"]);
    expect(ids(4)).toEqual(["a", "b"]);
    expect(ids(14)).toEqual(["a", "b", "c"]);
  });

  it("ends with all groups", () => {
    expect(ids(15)).toEqual(["a", "b", "c", "d"]);
    expect(ids(1000)).toEqual(["a", "b", "c", "d"]);
    expect(leadingGroups([], 10)).toEqual([]);
  });
});
