import { describe, expect, it } from "vitest";
import { SETTINGS_DEFAULTS } from "../../../../shared/settingsSchema";
import { initialSettings } from "./useSettingsStore";

describe("initialSettings", () => {
  it("starts from the settings loaded before the first render", () => {
    const settings = initialSettings({ language: "en", priorityGames: ["Rust"] }, false);
    expect(settings.language).toBe("en");
    expect(settings.priorityGames).toEqual(["Rust"]);
  });

  it("falls back to the defaults when nothing was loaded", () => {
    expect(initialSettings(null, false)).toEqual({ ...SETTINGS_DEFAULTS, demoMode: false });
  });

  it("takes demo mode from the window, not the file", () => {
    expect(initialSettings({ demoMode: false }, true).demoMode).toBe(true);
  });
});
