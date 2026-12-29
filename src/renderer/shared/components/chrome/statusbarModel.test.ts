import { describe, expect, it } from "vitest";
import {
  resolveStatusbarDrops,
  resolveStatusbarEngine,
  resolveStatusbarSync,
} from "./statusbarModel";

describe("resolveStatusbarEngine", () => {
  const base = {
    autopilotState: "running" as const,
    decision: "no-target" as const,
    loading: false,
  };

  it("says starting while the first data loads", () => {
    expect(resolveStatusbarEngine({ ...base, loading: true })).toEqual({
      key: "statusbar.engine.starting",
      tone: "dim",
    });
  });

  it("says running when a channel is watched, also while loading", () => {
    expect(
      resolveStatusbarEngine({ ...base, decision: "watching-progress", loading: true }),
    ).toEqual({ key: "statusbar.engine.running", tone: "ok" });
  });

  it("lets a user pause win", () => {
    expect(
      resolveStatusbarEngine({ ...base, autopilotState: "paused", decision: "watching-progress" }),
    ).toEqual({ key: "statusbar.engine.paused", tone: "warn" });
  });

  it("maps the other decisions", () => {
    expect(resolveStatusbarEngine({ ...base, decision: "watching-no-farmable" }).key).toBe(
      "statusbar.engine.standby",
    );
    expect(resolveStatusbarEngine(base).key).toBe("statusbar.engine.idle");
  });

  it("says on hold, not paused, for a break the engine takes", () => {
    expect(resolveStatusbarEngine({ ...base, decision: "suppressed" })).toEqual({
      key: "statusbar.engine.hold",
      tone: "warn",
    });
    expect(resolveStatusbarEngine({ ...base, decision: "cooldown" })).toEqual({
      key: "statusbar.engine.hold",
      tone: "dim",
    });
    // The user's own pause keeps its word, also during a hold.
    expect(
      resolveStatusbarEngine({ ...base, autopilotState: "paused", decision: "suppressed" }).key,
    ).toBe("statusbar.engine.paused");
  });
});

describe("resolveStatusbarDrops", () => {
  const base = { loading: false, game: "VALORANT", claimed: 1, total: 4 };

  it("names the game the count is about", () => {
    expect(resolveStatusbarDrops(base)).toEqual({
      kind: "count",
      game: "VALORANT",
      claimed: 1,
      total: 4,
    });
  });

  it("shows nothing without a game or without drops", () => {
    expect(resolveStatusbarDrops({ ...base, game: " ", claimed: 0, total: 0 })).toBeNull();
    expect(resolveStatusbarDrops({ ...base, claimed: 0, total: 0 })).toBeNull();
  });

  it("is a placeholder while the first data loads", () => {
    expect(resolveStatusbarDrops({ ...base, loading: true, game: "" })).toEqual({
      kind: "loading",
    });
  });
});

describe("resolveStatusbarSync", () => {
  const base = {
    lastWatchOk: 0,
    inventoryFetchedAt: null,
    inventoryFailed: false,
    watchFailed: false,
  };

  it("is null before Twitch ever answered", () => {
    expect(resolveStatusbarSync(base)).toEqual({ at: null, warn: false });
  });

  it("takes the newer of watch ping and drop check", () => {
    expect(resolveStatusbarSync({ ...base, lastWatchOk: 200, inventoryFetchedAt: 100 }).at).toBe(
      200,
    );
    expect(resolveStatusbarSync({ ...base, lastWatchOk: 0, inventoryFetchedAt: 100 }).at).toBe(100);
  });

  it("warns when the drop check or the watch ping failed", () => {
    expect(resolveStatusbarSync({ ...base, inventoryFailed: true }).warn).toBe(true);
    expect(resolveStatusbarSync({ ...base, watchFailed: true }).warn).toBe(true);
  });
});
