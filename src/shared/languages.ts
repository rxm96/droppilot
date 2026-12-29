/**
 * The languages DropPilot speaks, in the order the settings list them. Each has
 * a dictionary in `locales/<code>.json`; the names are shown as they are, in
 * their own language. The code is a BCP 47 tag, so `Intl` and `toLocaleString`
 * take it directly.
 */
export const LANGUAGES = [
  { code: "en", name: "English" },
  { code: "de", name: "Deutsch" },
  { code: "es", name: "Español" },
  { code: "fr", name: "Français" },
  { code: "it", name: "Italiano" },
  { code: "pl", name: "Polski" },
  { code: "pt-BR", name: "Português (Brasil)" },
  { code: "ru", name: "Русский" },
  { code: "tr", name: "Türkçe" },
] as const;

export type Language = (typeof LANGUAGES)[number]["code"];

export const LANGUAGE_CODES: readonly Language[] = LANGUAGES.map((language) => language.code);
