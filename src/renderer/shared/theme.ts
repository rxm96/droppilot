import { useCallback, useState } from "react";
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

/**
 * Sets `--dp-accent` (also as the primary button fill) and the three tokens
 * derived from it with `color-mix()`:
 * hover (15% white), soft (12% alpha, tint backgrounds) and glow (40% alpha).
 * null removes them, so the defaults in app.css apply again.
 */
function applyAccent(accent: string | null) {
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
  style.setProperty("--dp-accent", accent);
  style.setProperty("--dp-accent-fill", accent);
  style.setProperty("--dp-accent-hover", `color-mix(in srgb, ${accent} 85%, white 15%)`);
  style.setProperty("--dp-accent-soft", `color-mix(in srgb, ${accent} 12%, transparent)`);
  style.setProperty("--dp-accent-glow", `color-mix(in srgb, ${accent} 40%, transparent)`);
}

/** Sets the fonts and loads their stylesheet (nothing to load for the default and system pairs). */
function applyFontPair(id: FontPairId) {
  const pair = getFontPair(id);
  ensureFontPairLoaded(pair);
  const style = document.documentElement.style;
  style.setProperty("--font-sans", pair.sans);
  style.setProperty("--font-mono", pair.mono);
}

const APPLY: { [K in keyof UiPrefs]: (value: UiPrefs[K]) => void } = {
  theme: applyTheme,
  accent: applyAccent,
  fontPair: applyFontPair,
};

let initial: UiPrefs = { theme: "light", accent: null, fontPair: DEFAULT_FONT_PAIR_ID };

/** Applies the stored prefs before the first render. */
export function initUiPrefs(settings: unknown): void {
  const prefs = uiPrefsFrom(settings);
  initial = { theme: prefs.theme, accent: prefs.accent, fontPair: prefs.fontPair };
  APPLY.theme(initial.theme);
  APPLY.accent(initial.accent);
  APPLY.fontPair(initial.fontPair);
  // Store the system theme once, so Rust paints the window background to match.
  if (!prefs.themeWasSet) void window.appApi?.settings.save({ theme: initial.theme });
}

function useUiPref<K extends keyof UiPrefs>(key: K) {
  const [value, setValue] = useState<UiPrefs[K]>(initial[key]);
  const set = useCallback(
    (next: UiPrefs[K]) => {
      setValue(next);
      APPLY[key](next);
      void window.appApi?.settings.save({ [key]: next });
    },
    [key],
  );
  return [value, set] as const;
}

export function useTheme() {
  const [theme, setTheme] = useUiPref("theme");
  return { theme, setTheme };
}

export function useAccent() {
  const [accent, setAccent] = useUiPref("accent");
  return { accent, setAccent };
}

export function useFontPair() {
  const [fontPair, setFontPair] = useUiPref("fontPair");
  return { fontPair, setFontPair };
}
