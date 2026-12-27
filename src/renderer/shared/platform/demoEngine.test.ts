import { describe, expect, it } from "vitest";
import {
  applyDemoCommand,
  buildDemoActivity,
  buildDemoSnapshot,
  parseDemoHold,
} from "./demoEngine";
import { EMPTY_SNAPSHOT } from "./engineStore";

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
    expect(s.cooldowns).toEqual({});
    expect(s.watchEngine.suppressionReason).toBeNull();
  });

  it("names the target's drop in progress, earning since the start", () => {
    const s = buildDemoSnapshot(NOW);
    const { totalDrops, claimedDrops, canWatchTarget, activeDrop } = s.targetDrops;
    const drops = s.inventory.status === "ready" ? s.inventory.items : [];
    const ofTarget = drops.filter((i) => i.game === s.activeTargetGame);
    expect(totalDrops).toBe(ofTarget.length);
    expect(claimedDrops).toBe(ofTarget.filter((i) => i.status === "claimed").length);
    expect(canWatchTarget).toBe(true);
    expect(ofTarget.find((i) => i.id === activeDrop?.id)?.status).toBe("progress");
    expect(activeDrop?.progressAnchorAt).toBe(NOW);
  });

  it("has a hold sample in the engine's shape: both targets empty, the game in cooldown", () => {
    const game = buildDemoSnapshot(NOW).activeTargetGame;
    const s = buildDemoSnapshot(NOW, true);
    expect(s.watching).toBeNull();
    expect(s.activeTargetGame).toBe("");
    expect(s.targetGame).toBe("");
    expect(s.targetDrops).toEqual(EMPTY_SNAPSHOT.targetDrops);
    expect(s.watchEngine.suppressionReason).toBeNull();
    expect(s.cooldowns).toEqual({ [game]: NOW + 9 * 60_000 });
  });
});

describe("parseDemoHold", () => {
  it("reads the sample hold from the URL", () => {
    expect(parseDemoHold("?demoHold")).toBe(true);
    expect(parseDemoHold("?lang=de&demoHold=1")).toBe(true);
    expect(parseDemoHold("")).toBe(false);
  });
});

describe("applyDemoCommand", () => {
  const start = buildDemoSnapshot(NOW);

  it("pauses and resumes", () => {
    const paused = applyDemoCommand(start, { type: "pause" }, NOW + 1);
    expect(paused.watching).toBeNull();
    expect(paused.autoSelectEnabled).toBe(false);
    // Paused: the drop stays the active one, but earns nothing.
    expect(paused.targetDrops.activeDrop?.id).toBe(start.targetDrops.activeDrop?.id);
    expect(paused.targetDrops.activeDrop?.progressAnchorAt).toBeNull();
    const resumed = applyDemoCommand(paused, { type: "resume" }, NOW + 2);
    expect(resumed.watching?.id).toBe(start.channels.channels[0].id);
    expect(resumed.autoSelectEnabled).toBe(true);
    expect(resumed.watchingSince).toBe(NOW + 2);
    expect(resumed.targetDrops.activeDrop?.progressAnchorAt).toBe(NOW + 2);
  });

  it("marks a picked channel as the user's pick until back to auto", () => {
    const channel = start.channels.channels[start.channels.channels.length - 1];
    const picked = applyDemoCommand(start, { type: "pickChannel", channel }, NOW + 1);
    expect(picked.watching?.id).toBe(channel.id);
    expect(picked.manualPickChannelId).toBe(channel.id);
    expect(picked.watchingSince).toBe(start.watchingSince);
    expect(picked.targetDrops.activeDrop?.progressAnchorAt).toBe(NOW + 1);
    const auto = applyDemoCommand(picked, { type: "returnToAuto" }, NOW + 2);
    expect(auto.manualPickChannelId).toBeNull();
    expect(auto.watching?.id).toBe(start.channels.channels[0].id);
  });

  it("ignores commands that need Twitch", () => {
    expect(applyDemoCommand(start, { type: "refreshInventory" }, NOW)).toBe(start);
    expect(applyDemoCommand(start, { type: "claimNow" }, NOW)).toBe(start);
  });
});

describe("buildDemoActivity", () => {
  it("has one entry of each kind, newest first, all in the past", () => {
    const list = buildDemoActivity(NOW);
    expect(new Set(list.map((e) => e.kind)).size).toBe(4);
    expect(list.every((e) => e.at < NOW)).toBe(true);
    expect(list.map((e) => e.id)).toEqual([...list.map((e) => e.id)].sort((a, b) => b - a));
  });
});
