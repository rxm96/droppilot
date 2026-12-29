import { createContext, useContext, useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import type { Language } from "../../shared/languages";
import de from "../../shared/locales/de.json";
import en from "../../shared/locales/en.json";

export type { Language };

type Dictionary = Record<string, string>;

/**
 * One flat key→string dictionary per language, in `src/shared/locales`. They
 * live there because the Rust side reads the same files for notifications and
 * the tray (`src-tauri/build.rs`).
 *
 * English (the fallback) and German (the default) are part of the bundle. The
 * other languages are loaded when they are first used (`loadLanguage`), so the
 * start costs the same however many languages there are.
 */
export const translations: Partial<Record<Language, Dictionary>> = { en, de };

const loaders = import.meta.glob<Dictionary>(
  ["../../shared/locales/*.json", "!**/en.json", "!**/de.json"],
  { import: "default" },
);

/** Makes `language` available to `translate`. Until then its texts are English. */
export async function loadLanguage(language: Language): Promise<void> {
  const load = loaders[`../../shared/locales/${language}.json`];
  if (!translations[language] && load) translations[language] = await load();
}

type I18nContextValue = {
  language: Language;
  t: (key: string, vars?: Record<string, string | number>) => string;
};

const I18nContext = createContext<I18nContextValue>({
  language: "en",
  t: (key) => key,
});

function format(str: string, vars?: Record<string, string | number>) {
  if (!vars) return str;
  return str.replace(/\{(\w+)\}/g, (_m, k) => (k in vars ? String(vars[k]) : _m));
}

export function translate(language: Language, key: string, vars?: Record<string, string | number>) {
  const fallback: Dictionary = en;
  const str = translations[language]?.[key] ?? fallback[key] ?? key;
  return format(str, vars);
}

export function I18nProvider({ language, children }: { language: Language; children: ReactNode }) {
  // The language on screen. It follows `language` once that dictionary is
  // loaded, so a switch never shows a half-translated window. main.tsx loads
  // the saved language before the first render.
  const [shown, setShown] = useState<Language>(() => (translations[language] ? language : "en"));
  useEffect(() => {
    let current = true;
    loadLanguage(language).then(
      () => current && setShown(language),
      (err: unknown) => console.error("language load failed", err),
    );
    return () => {
      current = false;
    };
  }, [language]);

  const t = useMemo(
    () => (key: string, vars?: Record<string, string | number>) => translate(shown, key, vars),
    [shown],
  );
  // For screen readers, and for CSS: `uppercase` on a Turkish "i" needs the language.
  useEffect(() => {
    document.documentElement.lang = shown;
  }, [shown]);

  return <I18nContext.Provider value={{ language: shown, t }}>{children}</I18nContext.Provider>;
}

export function useI18n() {
  return useContext(I18nContext);
}
