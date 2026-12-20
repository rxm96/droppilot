import { describe, expect, it } from "vitest";
import { DEFAULT_FONT_PAIR_ID } from "./fontPairs";
import {
  ACCENT_SOFT_SHARE,
  contrastRatio,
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

/** `--dp-accent-soft` over the darkest light surface, as the browser blends it. */
function softTint(accent: string): string {
  const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const [a, b] = [channels(accent), channels(LIGHT_TEXT_BACKGROUND)];
  const mixed = a.map((c, i) => Math.round(c * ACCENT_SOFT_SHARE + b[i] * (1 - ACCENT_SOFT_SHARE)));
  return `#${mixed.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

describe("textAccentFor", () => {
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

  it("keeps the picked color in the dark theme", () => {
    for (const color of presets) expect(textAccentFor(color, "dark")).toBe(color);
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
