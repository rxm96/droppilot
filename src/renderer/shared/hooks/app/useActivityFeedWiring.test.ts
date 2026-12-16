import { describe, expect, it } from "vitest";
import type { AutoSwitchInfo } from "@renderer/shared/types";
import { isNewSwitch } from "./useActivityFeedWiring";

const at = (time: number) => ({ at: time, reason: "priority" }) as unknown as AutoSwitchInfo;

describe("isNewSwitch", () => {
  it("records a switch once, however many copies of it arrive", () => {
    expect(isNewSwitch(at(5), null)).toBe(true);
    expect(isNewSwitch(at(5), 5)).toBe(false);
    expect(isNewSwitch(at(9), 5)).toBe(true);
  });

  it("ignores a missing switch", () => {
    expect(isNewSwitch(null, 5)).toBe(false);
  });
});
