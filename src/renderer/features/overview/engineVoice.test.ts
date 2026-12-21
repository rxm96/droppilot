import { describe, expect, it } from "vitest";
import { narrateHold, narrateHoldNext, resolveEngineHold } from "./engineVoice";

const DICT: Record<string, string> = {
  "overview.hold.stallStop":
    "DropPilot left {game} because no minutes counted; it tries again in {time}.",
  "overview.hold.cooldown":
    "{game} counted no minutes recently; DropPilot tries it again in {time}.",
  "overview.hold.manualStop": "You stopped watching {game}; DropPilot picks it again in {time}.",
  "overview.hold.next": "DropPilot tries {game} again in {time}.",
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
  paused: false,
};

describe("resolveEngineHold", () => {
  it("is null while the engine is not holding anything back", () => {
    expect(
      resolveEngineHold({ ...base, decision: "watching-progress", targetGame: "VALORANT" }),
    ).toBeNull();
    expect(resolveEngineHold({ ...base, decision: "idle-no-channels" })).toBeNull();
  });

  it("stall-stop: the game's cooldown, not the 1 min suppression, says when it is retried", () => {
    const hold = resolveEngineHold({
      ...base,
      decision: "suppressed",
      suppression: { game: "VALORANT", reason: "stall-stop", holdUntil: NOW + MIN },
      activeCooldowns: [
        { game: "Rust", until: NOW + 3 * MIN },
        { game: "valorant ", until: NOW + 9 * MIN },
      ],
    });
    expect(hold).toEqual({ kind: "stall-stop", game: "VALORANT", until: NOW + 9 * MIN });
  });

  it("stall-stop without a cooldown falls back to the suppression end", () => {
    const hold = resolveEngineHold({
      ...base,
      decision: "suppressed",
      suppression: { game: "VALORANT", reason: "stall-stop", holdUntil: NOW + MIN },
    });
    expect(hold?.until).toBe(NOW + MIN);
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

  it("manual-stop is a hold only while not paused", () => {
    const input = {
      ...base,
      decision: "suppressed" as const,
      suppression: { game: "Rust", reason: "manual-stop" as const, holdUntil: NOW + 2 * MIN },
    };
    expect(resolveEngineHold(input)).toEqual({
      kind: "manual-stop",
      game: "Rust",
      until: NOW + 2 * MIN,
    });
    expect(resolveEngineHold({ ...input, paused: true })).toBeNull();
  });
});

describe("narrateHold", () => {
  it("stall-stop with minutes rounded up", () => {
    expect(
      narrateHold({ kind: "stall-stop", game: "VALORANT", until: NOW + 8 * MIN + 1 }, NOW, t),
    ).toBe("DropPilot left VALORANT because no minutes counted; it tries again in 9 min.");
  });

  it("cooldown", () => {
    expect(narrateHold({ kind: "cooldown", game: "Rust", until: NOW + 18 * MIN }, NOW, t)).toBe(
      "Rust counted no minutes recently; DropPilot tries it again in 18 min.",
    );
  });

  it("manual-stop", () => {
    expect(narrateHold({ kind: "manual-stop", game: "Rust", until: NOW + 30_000 }, NOW, t)).toBe(
      "You stopped watching Rust; DropPilot picks it again in 1 min.",
    );
  });

  it("says 'a moment' when the end is unknown or passed", () => {
    expect(narrateHold({ kind: "cooldown", game: "Rust", until: null }, NOW, t)).toBe(
      "Rust counted no minutes recently; DropPilot tries it again in a moment.",
    );
    expect(narrateHold({ kind: "stall-stop", game: "Rust", until: NOW - 1 }, NOW, t)).toContain(
      "in a moment",
    );
  });

  it("the 'next' line names only the retry", () => {
    expect(
      narrateHoldNext({ kind: "stall-stop", game: "VALORANT", until: NOW + 9 * MIN }, NOW, t),
    ).toBe("DropPilot tries VALORANT again in 9 min.");
  });
});
