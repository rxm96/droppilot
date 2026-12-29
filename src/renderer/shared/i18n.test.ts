import { beforeAll, describe, expect, it } from "vitest";
import { LANGUAGE_CODES } from "../../shared/languages";
import { loadLanguage, translate, translations as loaded } from "./i18n";

const placeholders = (str: string) => [...str.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

type Dictionaries = Record<(typeof LANGUAGE_CODES)[number], Record<string, string>>;
/** Every dictionary, once `beforeAll` has loaded the ones that are not bundled. */
const translations = loaded as Dictionaries;

beforeAll(async () => {
  await Promise.all(LANGUAGE_CODES.map(loadLanguage));
});

describe("i18n dictionaries", () => {
  const enKeys = Object.keys(translations.en);

  it("has a dictionary for every language of the settings", () => {
    expect(Object.keys(translations).sort()).toEqual([...LANGUAGE_CODES].sort());
  });

  describe.each(LANGUAGE_CODES.filter((code) => code !== "en"))("%s", (code) => {
    it("has every English key", () => {
      expect(enKeys.filter((key) => !(key in translations[code]))).toEqual([]);
    });

    it("has no key English lacks", () => {
      const extra = Object.keys(translations[code]).filter((key) => !(key in translations.en));
      expect(extra).toEqual([]);
    });

    it("uses the same placeholders as English", () => {
      const dict = translations[code];
      const mismatched = enKeys
        .filter((key) => key in dict)
        .filter(
          (key) => placeholders(translations.en[key]).join() !== placeholders(dict[key]).join(),
        );
      expect(mismatched).toEqual([]);
    });
  });

  it("has no empty strings", () => {
    const empty = LANGUAGE_CODES.flatMap((lang) =>
      Object.entries(translations[lang])
        .filter(([, value]) => value.trim() === "")
        .map(([key]) => `${lang}:${key}`),
    );
    expect(empty).toEqual([]);
  });
});

describe("translate", () => {
  it("fills placeholders and falls back to the key", () => {
    expect(translate("en", "nav.dropsNeedYou", { count: 3 })).toBe("3 need you");
    expect(translate("de", "does.not.exist")).toBe("does.not.exist");
  });

  it("is English until a language is loaded, per key too", async () => {
    expect(translate("xx" as "en", "tray.quit")).toBe("Quit");
    await loadLanguage("xx" as "en");
    expect(translate("xx" as "en", "tray.quit")).toBe("Quit");
  });

  it("speaks every language", () => {
    expect(translate("pt-BR", "settings.language")).toBe("Idioma");
    expect(translate("ru", "tray.quit")).toBe("Выход");
  });
});
