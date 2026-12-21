import { describe, expect, it } from "vitest";
import type { AutoSwitchInfo, ErrorInfo, WatchingState } from "@renderer/shared/types";
import { isNewSwitch, isNewWatchError, isWatchStart } from "./useActivityFeedWiring";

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

describe("first snapshot only sets the baseline", () => {
  const watching = { id: "1" } as unknown as WatchingState;
  const err = (message: string) => ({ code: "E", message }) as unknown as ErrorInfo;

  it("watch start: not on the first snapshot, only on a real change", () => {
    expect(isWatchStart(undefined, watching)).toBe(false);
    expect(isWatchStart(null, watching)).toBe(true);
    expect(isWatchStart(watching, watching)).toBe(false);
    expect(isWatchStart(null, null)).toBe(false);
  });

  it("watch error: nothing on the first snapshot, new or changed afterwards", () => {
    expect(isNewWatchError(undefined, err("a"))).toBe(false);
    expect(isNewWatchError(null, err("a"))).toBe(true);
    expect(isNewWatchError(err("a"), err("a"))).toBe(false);
    expect(isNewWatchError(err("a"), err("b"))).toBe(true);
    expect(isNewWatchError(err("a"), null)).toBe(false);
  });
});
