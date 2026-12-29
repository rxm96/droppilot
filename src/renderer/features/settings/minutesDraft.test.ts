import { describe, expect, it } from "vitest";
import { minutesFromDraft } from "./minutesDraft";

describe("minutesFromDraft", () => {
  it("takes a typed number inside the limits as it is", () => {
    expect(minutesFromDraft("30", 1, 60)).toBe(30);
    expect(minutesFromDraft("120", 60)).toBe(120);
  });

  it("holds the number inside the limits", () => {
    expect(minutesFromDraft("130", 1, 60)).toBe(60);
    expect(minutesFromDraft("0", 1, 60)).toBe(1);
    expect(minutesFromDraft("-5", 1, 60)).toBe(1);
    expect(minutesFromDraft("5", 60)).toBe(60);
  });

  it("has no number for an emptied or unreadable field", () => {
    expect(minutesFromDraft("", 1, 60)).toBeNull();
    expect(minutesFromDraft("  ", 1, 60)).toBeNull();
    expect(minutesFromDraft("abc", 1, 60)).toBeNull();
  });
});
