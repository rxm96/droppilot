import { describe, expect, it } from "vitest";
import { DEFAULT_FONT_PAIR_ID } from "./fontPairs";
import {
  ACCENT_SOFT_SHARE,
  contrastRatio,
  DARK_TEXT_BACKGROUND,
  fillAccentFor,
  INK,
  LIGHT_TEXT_BACKGROUND,
  MIN_TEXT_CONTRAST,
  textAccentFor,
  uiPrefsFrom,
} from "./theme";

describe("uiPrefsFrom", () => {
  it("takes the stored prefs", () => {
    const p = uiPrefsFrom({ theme: "dark", accent: "#ff5500", fontPair: "modern" });
    expect(p).toMatchObject({ theme: "dark", themeWasSet: true, accent: "#ff5500" });
    expect(p.fontPair).toBe("modern");
  });

  it("falls back for missing or invalid values", () => {
    const p = uiPrefsFrom({ theme: "system", accent: "red", fontPair: 7 });
    expect(p.themeWasSet).toBe(false);
    expect(["light", "dark"]).toContain(p.theme);
    expect(p.accent).toBeNull();
    expect(p.fontPair).toBe(DEFAULT_FONT_PAIR_ID);
    expect(uiPrefsFrom(null).accent).toBeNull();
  });
});

/** `--dp-accent-soft` over a surface (the darkest light one unless given), as the browser blends it. */
function softTint(accent: string, surface = LIGHT_TEXT_BACKGROUND): string {
  const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const [a, b] = [channels(accent), channels(surface)];
  const mixed = a.map((c, i) => Math.round(c * ACCENT_SOFT_SHARE + b[i] * (1 - ACCENT_SOFT_SHARE)));
  return `#${mixed.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

// The presets of AccentPicker.tsx.
const presets = [
  "#a78bfa",
  "#818cf8",
  "#38bdf8",
  "#34d399",
  "#fbbf24",
  "#fb923c",
  "#fb7185",
  "#94a3b8",
];
/** Custom picks too dark for near-black button text. */
const darkPicks = ["#3b1d8f", "#000000", "#7f1d1d"];

describe("fillAccentFor", () => {
  it("keeps every preset", () => {
    for (const color of presets) expect(fillAccentFor(color)).toBe(color);
  });

  it("lightens a dark pick until button text is readable on it", () => {
    for (const color of darkPicks) {
      expect(contrastRatio(INK, color)).toBeLessThan(MIN_TEXT_CONTRAST);
      expect(contrastRatio(INK, fillAccentFor(color))).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
    }
  });

  it("lightens only as much as needed", () => {
    expect(contrastRatio(INK, fillAccentFor("#3b1d8f"))).toBeLessThan(MIN_TEXT_CONTRAST + 0.3);
  });
});

describe("textAccentFor", () => {
  it("keeps the picked color in the dark theme", () => {
    for (const color of presets) expect(textAccentFor(color, "dark")).toBe(color);
  });

  it("makes a dark pick readable as text in the dark theme", () => {
    for (const color of darkPicks) {
      const text = textAccentFor(color, "dark");
      const tint = softTint(fillAccentFor(color), DARK_TEXT_BACKGROUND);
      expect(contrastRatio(text, DARK_TEXT_BACKGROUND)).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
      expect(contrastRatio(text, tint)).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
    }
  });

  it("makes a dark pick readable as text in the light theme", () => {
    for (const color of darkPicks) {
      const text = textAccentFor(color, "light");
      const tint = softTint(fillAccentFor(color));
      expect(contrastRatio(text, tint)).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
    }
  });

  it("makes every preset readable as text in the light theme", () => {
    for (const color of presets) {
      const text = textAccentFor(color, "light");
      expect(contrastRatio(text, LIGHT_TEXT_BACKGROUND)).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
      expect(contrastRatio(text, "#ffffff")).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
      expect(contrastRatio(text, softTint(color))).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
    }
  });

  it("leaves a color that is already dark enough alone", () => {
    expect(textAccentFor("#5b21b6", "light")).toBe("#5b21b6");
  });

  it("darkens only as much as needed", () => {
    const text = textAccentFor("#fbbf24", "light");
    expect(contrastRatio(text, softTint("#fbbf24"))).toBeLessThan(MIN_TEXT_CONTRAST + 0.3);
  });
});
