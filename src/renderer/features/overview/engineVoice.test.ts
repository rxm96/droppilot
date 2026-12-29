import { describe, expect, it } from "vitest";
import { narrateHold, resolveEngineHold, resolveWhyVoice } from "./engineVoice";

const DICT: Record<string, string> = {
  "overview.hold.cooldown":
    "No stream of {game} is earning drop minutes right now; DropPilot tries again in {time}.",
  "overview.hold.manualStop": "You stopped watching {game}; DropPilot picks it again in {time}.",
  "overview.hold.minutes": "{min} min",
  "overview.hold.soon": "a moment",
};

const t = (key: string, vars?: Record<string, string | number>): string => {
  const template = DICT[key] ?? key;
  return vars ? template.replace(/\{(\w+)\}/g, (_, name) => String(vars[name] ?? "")) : template;
};

const NOW = 1_000_000_000_000;
const MIN = 60_000;
const base = {
  suppression: null,
  activeCooldowns: [],
  targetGame: "",
};

describe("resolveEngineHold", () => {
  it("is null while the engine is not holding anything back", () => {
    expect(
      resolveEngineHold({ ...base, decision: "watching-progress", targetGame: "VALORANT" }),
    ).toBeNull();
    expect(resolveEngineHold({ ...base, decision: "idle-no-channels" })).toBeNull();
  });

  it("cooldown with both targets empty (the engine gave up): the game comes from the cooldown", () => {
    const hold = resolveEngineHold({
      ...base,
      decision: "cooldown",
      suppression: { game: "VALORANT", reason: "stall-stop", holdUntil: NOW + MIN },
      activeCooldowns: [{ game: "VALORANT", until: NOW + 9 * MIN }],
    });
    expect(hold).toEqual({ kind: "cooldown", game: "VALORANT", until: NOW + 9 * MIN });
  });

  it("cooldown: the target game's own cooldown", () => {
    const hold = resolveEngineHold({
      ...base,
      decision: "cooldown",
      targetGame: "Rust",
      activeCooldowns: [
        { game: "VALORANT", until: NOW + 2 * MIN },
        { game: "Rust", until: NOW + 18 * MIN },
      ],
    });
    expect(hold).toEqual({ kind: "cooldown", game: "Rust", until: NOW + 18 * MIN });
  });

  it("manual-stop", () => {
    const hold = resolveEngineHold({
      ...base,
      decision: "suppressed",
      suppression: { game: "Rust", reason: "manual-stop", holdUntil: NOW + 2 * MIN },
    });
    expect(hold).toEqual({ kind: "manual-stop", game: "Rust", until: NOW + 2 * MIN });
  });
});

describe("narrateHold", () => {
  it("cooldown with minutes rounded up", () => {
    expect(narrateHold({ kind: "cooldown", game: "Rust", until: NOW + 17 * MIN + 1 }, NOW, t)).toBe(
      "No stream of Rust is earning drop minutes right now; DropPilot tries again in 18 min.",
    );
  });

  it("manual-stop", () => {
    expect(narrateHold({ kind: "manual-stop", game: "Rust", until: NOW + 30_000 }, NOW, t)).toBe(
      "You stopped watching Rust; DropPilot picks it again in 1 min.",
    );
  });

  it("says 'a moment' when the end is unknown or passed", () => {
    expect(narrateHold({ kind: "cooldown", game: "Rust", until: null }, NOW, t)).toContain(
      "tries again in a moment.",
    );
    expect(narrateHold({ kind: "cooldown", game: "Rust", until: NOW - 1 }, NOW, t)).toContain(
      "in a moment",
    );
  });
});

describe("resolveWhyVoice", () => {
  it("says 'paused by you' for a user pause, whatever the decision is", () => {
    const paused = { decision: "suppressed", suppressionReason: "manual-stop" };
    // The manual-stop hold ended after two minutes; auto-select stays off.
    expect(
      resolveWhyVoice({ autopilot: "paused", decision: "idle-ready", suppressionReason: null }),
    ).toEqual(paused);
    // "Move on from stuck streams" off.
    expect(
      resolveWhyVoice({
        autopilot: "paused",
        decision: "idle-no-channels",
        suppressionReason: null,
      }),
    ).toEqual(paused);
    expect(
      resolveWhyVoice({ autopilot: "paused", decision: "cooldown", suppressionReason: null }),
    ).toEqual(paused);
  });

  it("keeps the engine's decision while the autopilot runs or is off", () => {
    expect(
      resolveWhyVoice({
        autopilot: "running",
        decision: "suppressed",
        suppressionReason: "stall-stop",
      }),
    ).toEqual({ decision: "suppressed", suppressionReason: "stall-stop" });
    expect(
      resolveWhyVoice({ autopilot: "off", decision: "no-target", suppressionReason: null }),
    ).toEqual({ decision: "no-target", suppressionReason: null });
  });
});
