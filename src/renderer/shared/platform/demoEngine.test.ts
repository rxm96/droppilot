import { describe, expect, it } from "vitest";
import { applyDemoCommand, buildDemoSnapshot, parseDemoHold } from "./demoEngine";

const NOW = Date.UTC(2026, 11, 18, 12);

describe("buildDemoSnapshot", () => {
  it("watches a sample channel of a game with a drop in progress", () => {
    const s = buildDemoSnapshot(NOW);
    expect(s.inventory.status).toBe("ready");
    expect(s.activeTargetGame).not.toBe("");
    expect(s.watching?.game).toBe(s.activeTargetGame);
    expect(s.channels.game).toBe(s.activeTargetGame);
    expect(s.channels.channels.length).toBeGreaterThan(0);
    expect(s.campaigns.length).toBeGreaterThan(0);
    expect(s.watchStartedAt).toBe(NOW);
    expect(s.cooldowns).toEqual({});
    expect(s.watchEngine.suppressionReason).toBeNull();
  });

  it("has a stall-stop sample: nothing watched, the game suppressed and in cooldown", () => {
    const s = buildDemoSnapshot(NOW, "stall-stop");
    expect(s.watching).toBeNull();
    expect(s.targetGame).toBe("");
    expect(s.watchEngine).toEqual({
      suppressedTargetGame: s.activeTargetGame,
      suppressionReason: "stall-stop",
      suppressedAt: NOW,
    });
    expect(s.cooldowns[s.activeTargetGame]).toBe(NOW + 9 * 60_000);
  });

  it("has a cooldown sample: the target waits out its cooldown", () => {
    const s = buildDemoSnapshot(NOW, "cooldown");
    expect(s.watching).toBeNull();
    expect(s.targetGame).toBe(s.activeTargetGame);
    expect(s.cooldowns[s.targetGame]).toBe(NOW + 18 * 60_000);
  });
});

describe("parseDemoHold", () => {
  it("reads the sample hold from the URL", () => {
    expect(parseDemoHold("?demoHold=stall-stop")).toBe("stall-stop");
    expect(parseDemoHold("?demoHold=cooldown")).toBe("cooldown");
    expect(parseDemoHold("?demoHold=nope")).toBeNull();
    expect(parseDemoHold("")).toBeNull();
  });
});

describe("applyDemoCommand", () => {
  const start = buildDemoSnapshot(NOW);

  it("pauses and resumes", () => {
    const paused = applyDemoCommand(start, { type: "pause" }, NOW + 1);
    expect(paused.watching).toBeNull();
    expect(paused.autoSelectEnabled).toBe(false);
    const resumed = applyDemoCommand(paused, { type: "resume" }, NOW + 2);
    expect(resumed.watching?.id).toBe(start.channels.channels[0].id);
    expect(resumed.autoSelectEnabled).toBe(true);
    expect(resumed.watchingSince).toBe(NOW + 2);
  });

  it("marks a picked channel as the user's pick until back to auto", () => {
    const channel = start.channels.channels[start.channels.channels.length - 1];
    const picked = applyDemoCommand(start, { type: "pickChannel", channel }, NOW + 1);
    expect(picked.watching?.id).toBe(channel.id);
    expect(picked.manualPickChannelId).toBe(channel.id);
    expect(picked.watchingSince).toBe(start.watchingSince);
    const auto = applyDemoCommand(picked, { type: "returnToAuto" }, NOW + 2);
    expect(auto.manualPickChannelId).toBeNull();
    expect(auto.watching?.id).toBe(start.channels.channels[0].id);
  });

  it("ignores commands that need Twitch", () => {
    expect(applyDemoCommand(start, { type: "refreshInventory" }, NOW)).toBe(start);
    expect(applyDemoCommand(start, { type: "claimNow" }, NOW)).toBe(start);
  });
});
