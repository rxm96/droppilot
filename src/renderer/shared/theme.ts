import {
  DEFAULT_FONT_PAIR_ID,
  ensureFontPairLoaded,
  getFontPair,
  isValidFontPairId,
  type FontPairId,
} from "./fontPairs";

export type ThemePreference = "light" | "dark";

/** Theme, accent and font live in settings.json; the window is hidden until they apply. */
export type UiPrefs = {
  theme: ThemePreference;
  /** null: the accent of the CSS tokens in app.css. */
  accent: string | null;
  fontPair: FontPairId;
};

/** #rgb / #rrggbb (no alpha: the accent is a solid color). */
const HEX_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

function systemTheme(): ThemePreference {
  if (typeof window === "undefined" || !window.matchMedia) return "light";
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/** The prefs in a settings object; a missing theme follows the system. */
export function uiPrefsFrom(settings: unknown): UiPrefs & { themeWasSet: boolean } {
  const s = (settings ?? {}) as { theme?: unknown; accent?: unknown; fontPair?: unknown };
  const themeWasSet = s.theme === "light" || s.theme === "dark";
  return {
    theme: themeWasSet ? (s.theme as ThemePreference) : systemTheme(),
    themeWasSet,
    accent: typeof s.accent === "string" && HEX_RE.test(s.accent) ? s.accent : null,
    fontPair: isValidFontPairId(s.fontPair) ? s.fontPair : DEFAULT_FONT_PAIR_ID,
  };
}

function applyTheme(theme: ThemePreference) {
  const root = document.documentElement;
  root.classList.toggle("dark", theme === "dark");
  root.dataset.theme = theme;
}

/** sRGB channel values 0..255 of a #rgb / #rrggbb color. */
function hexToRgb(hex: string): [number, number, number] {
  let h = hex.slice(1);
  if (h.length === 3) h = [...h].map((c) => c + c).join("");
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
}

function rgbToHex(rgb: [number, number, number]): string {
  return `#${rgb.map((c) => Math.round(c).toString(16).padStart(2, "0")).join("")}`;
}

/** WCAG relative luminance. */
function luminance([r, g, b]: [number, number, number]): number {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/** WCAG contrast ratio of two hex colors (1..21). */
export function contrastRatio(a: string, b: string): number {
  const la = luminance(hexToRgb(a));
  const lb = luminance(hexToRgb(b));
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** The darkest light-theme surface accent text sits on (`--dp-bg-chrome`). */
export const LIGHT_TEXT_BACKGROUND = "#f4f3ef";
/** The lightest dark-theme surface accent text sits on (`--dp-bg-elevated-2`). */
export const DARK_TEXT_BACKGROUND = "#14171c";
/** Text on accent fills (`--dp-ink`). */
export const INK = "#0a0b0d";
/** WCAG AA for normal text. */
export const MIN_TEXT_CONTRAST = 4.5;
/** Share of the accent in `--dp-accent-soft`. */
export const ACCENT_SOFT_SHARE = 0.12;

type Rgb = [number, number, number];

/** `color-mix(in srgb, a share, b)` on hex colors. */
function mix(a: string, b: string, share: number): Rgb {
  const [ca, cb] = [hexToRgb(a), hexToRgb(b)];
  return ca.map((c, i) => c * share + cb[i] * (1 - share)) as Rgb;
}

/**
 * The first shade of `color` on the way to black or white, in steps of 1%, that
 * is readable on `background`: the color itself when it already is.
 */
function readableShade(color: string, toward: "black" | "white", background: string): string {
  const end = toward === "white" ? 255 : 0;
  const rgb = hexToRgb(color);
  for (let keep = 100; keep > 0; keep -= 1) {
    const candidate = rgbToHex(rgb.map((c) => end + ((c - end) * keep) / 100) as Rgb);
    if (contrastRatio(candidate, background) >= MIN_TEXT_CONTRAST) return candidate;
  }
  return toward === "white" ? "#ffffff" : "#000000";
}

/**
 * The accent as a fill (primary buttons, bars, switches): the picked color,
 * lightened (mixed with white) just enough for `--dp-ink` text on it to reach
 * 4.5:1. The presets are light enough; only a dark custom color changes.
 */
export function fillAccentFor(accent: string): string {
  return readableShade(accent, "white", INK);
}

/**
 * The accent as a text color: readable (4.5:1) on the accent tint
 * (`--dp-accent-soft`, behind the active settings entry and the highlighted row)
 * over the theme's least contrasting surface. Dark theme: the fill, lightened
 * further where a dark custom color needs it. Light theme: the picked color
 * darkened (mixed with black), so light presets like amber stay readable.
 */
export function textAccentFor(accent: string, theme: ThemePreference): string {
  const fill = fillAccentFor(accent);
  const surface = theme === "dark" ? DARK_TEXT_BACKGROUND : LIGHT_TEXT_BACKGROUND;
  const tint = rgbToHex(mix(fill, surface, ACCENT_SOFT_SHARE));
  return theme === "dark"
    ? readableShade(fill, "white", tint)
    : readableShade(accent, "black", tint);
}

/**
 * Sets `--dp-accent` (the accent as text) and `--dp-accent-fill` (bars, switches,
 * primary buttons), plus the three tokens derived from the fill with `color-mix()`:
 * hover (15% white), soft (12% alpha, tint backgrounds) and glow (40% alpha).
 * Both are shades of the pick that stay readable, see `fillAccentFor` and
 * `textAccentFor`.
 * null removes them, so the defaults in app.css apply again.
 */
function applyAccent(accent: string | null, theme: ThemePreference) {
  const style = document.documentElement.style;
  if (accent === null || !HEX_RE.test(accent)) {
    for (const p of [
      "--dp-accent",
      "--dp-accent-fill",
      "--dp-accent-hover",
      "--dp-accent-soft",
      "--dp-accent-glow",
    ])
      style.removeProperty(p);
    return;
  }
  const fill = fillAccentFor(accent);
  style.setProperty("--dp-accent", textAccentFor(accent, theme));
  style.setProperty("--dp-accent-fill", fill);
  style.setProperty("--dp-accent-hover", `color-mix(in srgb, ${fill} 85%, white 15%)`);
  style.setProperty(
    "--dp-accent-soft",
    `color-mix(in srgb, ${fill} ${ACCENT_SOFT_SHARE * 100}%, transparent)`,
  );
  style.setProperty("--dp-accent-glow", `color-mix(in srgb, ${fill} 40%, transparent)`);
}

/** Sets the fonts and loads their stylesheet (nothing to load for the default and system pairs). */
function applyFontPair(id: FontPairId) {
  const pair = getFontPair(id);
  ensureFontPairLoaded(pair);
  const style = document.documentElement.style;
  style.setProperty("--font-sans", pair.sans);
  style.setProperty("--font-mono", pair.mono);
}

export function applyUiPrefs(prefs: UiPrefs): void {
  applyTheme(prefs.theme);
  applyAccent(prefs.accent, prefs.theme);
  applyFontPair(prefs.fontPair);
}

/** Applies the stored prefs before the first render; later changes come from `useAppModel`. */
export function initUiPrefs(settings: unknown): void {
  const prefs = uiPrefsFrom(settings);
  applyUiPrefs(prefs);
  // Store the system theme once, so Rust paints the window background to match.
  if (!prefs.themeWasSet) void window.appApi?.settings.save({ theme: prefs.theme });
}
