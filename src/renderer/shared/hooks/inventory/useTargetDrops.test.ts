import { describe, expect, it } from "vitest";
import type { EngineActiveDrop } from "@renderer/shared/platform/engineStore";
import { liveActiveDrop } from "./useTargetDrops";

const MIN = 60_000;
const NOW = 6_000_000;

const drop = (over: Partial<EngineActiveDrop> = {}): EngineActiveDrop => ({
  id: "drop-1",
  title: "Drop 1",
  requiredMinutes: 60,
  earnedMinutes: 20,
  progressAnchorAt: null,
  ...over,
});

describe("liveActiveDrop", () => {
  it("adds the minutes watched since the anchor", () => {
    const live = liveActiveDrop(drop({ progressAnchorAt: NOW - 10 * MIN }), NOW);
    expect(live.virtualEarned).toBe(30);
    expect(live.remainingMinutes).toBe(30);
    expect(live.eta).toBe(NOW + 30 * MIN);
    expect(live.earnedMinutes).toBe(20);
  });

  it("never credits more minutes than the drop needs", () => {
    const live = liveActiveDrop(drop({ progressAnchorAt: NOW - 90 * MIN }), NOW);
    expect(live.virtualEarned).toBe(60);
    expect(live.remainingMinutes).toBe(0);
    expect(live.eta).toBeNull();
  });

  it("gains nothing without an anchor", () => {
    const live = liveActiveDrop(drop(), NOW);
    expect(live.virtualEarned).toBe(20);
    expect(live.remainingMinutes).toBe(40);
    expect(live.eta).toBeNull();
  });

  it("counts nothing for an anchor that lies ahead", () => {
    const live = liveActiveDrop(drop({ progressAnchorAt: NOW + 5 * MIN }), NOW);
    expect(live.virtualEarned).toBe(20);
    expect(live.eta).toBe(NOW + 40 * MIN);
  });
});
