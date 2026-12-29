import { describe, expect, it } from "vitest";
import type { EngineActiveDrop } from "@renderer/shared/platform/engineStore";
import { isDropStalled, liveActiveDrop, STALL_DISTRUST_MS } from "./useTargetDrops";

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

  it("counts only what Twitch credited while stalled", () => {
    // 8 minutes by the clock, none of them credited.
    const live = liveActiveDrop(drop({ progressAnchorAt: NOW - 8 * MIN }), NOW, true);
    expect(live.virtualEarned).toBe(20);
    expect(live.remainingMinutes).toBe(40);
    expect(live.eta).toBeNull();
  });
});

describe("isDropStalled", () => {
  const tracker = (over: { lastProgressAt?: number; recoveryCount?: number } = {}) => ({
    lastProgressAt: NOW,
    recoveryCount: 0,
    ...over,
  });

  it("is not stalled without a tracker (not watching)", () => {
    expect(isDropStalled(null, NOW)).toBe(false);
  });

  it("trusts the stream up to the engine's limit without a credited minute", () => {
    expect(isDropStalled(tracker({ lastProgressAt: NOW - MIN }), NOW)).toBe(false);
    expect(isDropStalled(tracker({ lastProgressAt: NOW - STALL_DISTRUST_MS }), NOW)).toBe(false);
  });

  it("is stalled once the last credited minute is older than the limit", () => {
    expect(isDropStalled(tracker({ lastProgressAt: NOW - STALL_DISTRUST_MS - 1 }), NOW)).toBe(true);
    expect(isDropStalled(tracker({ lastProgressAt: NOW - 8 * MIN }), NOW)).toBe(true);
  });

  it("is stalled as soon as stall recovery has started", () => {
    expect(isDropStalled(tracker({ recoveryCount: 1 }), NOW)).toBe(true);
  });
});
