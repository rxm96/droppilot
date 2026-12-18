import { describe, expect, it } from "vitest";
import { isGameInCooldown } from "./gameCooldowns";

describe("gameCooldowns", () => {
  it("isGameInCooldown checks trimmed name against now", () => {
    const map = { Rust: 5_000 };
    expect(isGameInCooldown(map, " Rust ", 1_000)).toBe(true);
    expect(isGameInCooldown(map, "Rust", 5_000)).toBe(false);
    expect(isGameInCooldown(map, "Dota 2", 1_000)).toBe(false);
    expect(isGameInCooldown(map, "", 1_000)).toBe(false);
  });
});
