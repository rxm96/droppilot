import { describe, expect, it } from "vitest";
import {
  formatClockSince,
  formatEndsIn,
  formatRelative,
  formatUptime,
  formatReadyAt,
  heroMinutesLeft,
  resolveHeroProgress,
} from "./formatters";

describe("formatRelative", () => {
  const now = 1_000_000_000_000;

  it("returns '--' for null/undefined/non-finite", () => {
    expect(formatRelative(null, now)).toBe("--");
    expect(formatRelative(undefined, now)).toBe("--");
    expect(formatRelative(NaN, now)).toBe("--");
  });

  it("returns '--' for the idle/never-set sentinel (0 and negatives)", () => {
    // Regression: previously rendered "~20604d ago" (now - 0 since the epoch).
    expect(formatRelative(0, now)).toBe("--");
    expect(formatRelative(-5, now)).toBe("--");
  });

  it("formats recent timestamps as seconds/minutes/hours/days ago", () => {
    expect(formatRelative(now - 5_000, now)).toBe("5s ago");
    expect(formatRelative(now - 90_000, now)).toBe("1m ago");
    expect(formatRelative(now - 3 * 3_600_000 - 4 * 60_000, now)).toBe("3h 4m ago");
    expect(formatRelative(now - 2 * 86_400_000, now)).toBe("2d ago");
  });

  it("formats in German when asked", () => {
    expect(formatRelative(now - 13_000, now, "de")).toBe("vor 13 s");
    expect(formatRelative(now - 90_000, now, "de")).toBe("vor 1 Min.");
    expect(formatRelative(now - 3 * 3_600_000 - 4 * 60_000, now, "de")).toBe("vor 3 Std. 4 Min.");
    expect(formatRelative(now - 2 * 86_400_000, now, "de")).toBe("vor 2 T.");
    expect(formatRelative(0, now, "de")).toBe("--");
  });

  it("clamps future timestamps to 0s ago", () => {
    expect(formatRelative(now + 10_000, now)).toBe("0s ago");
  });
});

describe("formatUptime", () => {
  const now = 1_000_000_000_000;

  it("formats elapsed time as Hh MMm", () => {
    expect(formatUptime(now - (2 * 3_600_000 + 5 * 60_000), now)).toBe("2h 05m");
    expect(formatUptime(now, now)).toBe("0h 00m");
  });
});

describe("resolveHeroProgress", () => {
  it("returns null when nothing is being watched", () => {
    expect(resolveHeroProgress(null)).toBeNull();
    expect(resolveHeroProgress(undefined)).toBeNull();
    expect(resolveHeroProgress(Number.NaN)).toBeNull();
  });
  it("rounds and clamps the active drop's percent", () => {
    expect(resolveHeroProgress(33.4)).toBe(33);
    expect(resolveHeroProgress(-5)).toBe(0);
    expect(resolveHeroProgress(140)).toBe(100);
  });
});

describe("formatReadyAt", () => {
  const now = new Date(2026, 10, 6, 14, 14, 0).getTime();
  it("returns clock time and minutes left", () => {
    const eta = new Date(2026, 10, 6, 14, 34, 0).getTime();
    expect(formatReadyAt(eta, now)).toEqual({ clock: "14:34", minutesLeft: 20 });
  });
  it("zero-pads and rounds partial minutes up", () => {
    const eta = new Date(2026, 10, 7, 9, 5, 30).getTime();
    expect(formatReadyAt(eta, now)?.clock).toBe("09:05");
    expect(formatReadyAt(now + 61_000, now)?.minutesLeft).toBe(2);
  });
  it("returns null when there is no predictable ETA", () => {
    expect(formatReadyAt(null, now)).toBeNull();
    expect(formatReadyAt(Number.POSITIVE_INFINITY, now)).toBeNull();
  });
});

describe("formatEndsIn", () => {
  const now = Date.parse("2026-11-06T12:00:00Z");
  it("uses the largest whole unit, rounded down", () => {
    expect(formatEndsIn("2026-11-08T13:00:00Z", now)).toBe("2d");
    expect(formatEndsIn("2026-11-07T06:30:00Z", now)).toBe("18h");
    expect(formatEndsIn("2026-11-06T12:40:00Z", now)).toBe("40m");
    expect(formatEndsIn("2026-11-06T12:00:30Z", now)).toBe("1m");
  });
  it("returns null for missing, invalid or past end dates", () => {
    expect(formatEndsIn(undefined, now)).toBeNull();
    expect(formatEndsIn("not a date", now)).toBeNull();
    expect(formatEndsIn("2026-11-05T00:00:00Z", now)).toBeNull();
  });
});

describe("formatClockSince", () => {
  it("is the clock time for today", () => {
    const now = new Date(2026, 11, 18, 15, 0).getTime();
    expect(formatClockSince(new Date(2026, 11, 18, 14, 32).getTime(), now)).toBe("14:32");
  });

  it("puts the day in front for an older time", () => {
    const now = new Date(2026, 11, 18, 0, 10).getTime();
    expect(formatClockSince(new Date(2026, 11, 17, 23, 5).getTime(), now)).toBe("17.12. 23:05");
  });
});

describe("heroMinutesLeft", () => {
  const now = Date.UTC(2026, 0, 1, 12, 0, 0);

  it("counts down to the ETA when there is one", () => {
    expect(heroMinutesLeft({ eta: now + 39.5 * 60_000, earned: 10, required: 60, now })).toBe(40);
  });

  it("uses the drop's minutes without an ETA (paused, stalled)", () => {
    expect(heroMinutesLeft({ eta: null, earned: 20.4, required: 60, now })).toBe(40);
    expect(heroMinutesLeft({ eta: null, earned: 70, required: 60, now })).toBe(0);
  });

  it("is null when nothing is known", () => {
    expect(heroMinutesLeft({ eta: null, earned: null, required: null, now })).toBeNull();
    expect(heroMinutesLeft({ eta: null, earned: 0, required: 0, now })).toBeNull();
  });
});
