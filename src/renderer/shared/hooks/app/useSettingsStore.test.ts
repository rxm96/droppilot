import { describe, expect, it } from "vitest";
import { SETTINGS_DEFAULTS } from "../../../../shared/settingsSchema";
import {
  initialSettings,
  parseSettingsJson,
  settingsAfterFailedSave,
  toSettingsError,
} from "./useSettingsStore";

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

describe("settingsAfterFailedSave", () => {
  const onDisk = { ...SETTINGS_DEFAULTS, autoClaim: true };

  it("shows what is on disk, not the value the user just clicked", async () => {
    const shown = await settingsAfterFailedSave(async () => onDisk, onDisk);
    expect(shown.autoClaim).toBe(true);
  });

  it("falls back to the last saved settings when the file cannot be read", async () => {
    const shown = await settingsAfterFailedSave(
      () => Promise.reject(new Error("os error 5")),
      onDisk,
    );
    expect(shown).toEqual(onDisk);
  });
});

describe("toSettingsError", () => {
  it("keeps an Error message as the detail", () => {
    expect(toSettingsError("error.settings.save_failed", new Error("Access denied"))).toEqual({
      key: "error.settings.save_failed",
      detail: "Access denied",
    });
  });

  it("keeps a plain string rejection from Rust", () => {
    expect(toSettingsError("error.settings.save_failed", "os error 5").detail).toBe("os error 5");
  });

  it("has no detail for anything else", () => {
    expect(toSettingsError("error.settings.save_failed", { code: 1 }).detail).toBeNull();
    expect(toSettingsError("error.settings.save_failed", new Error("  ")).detail).toBeNull();
  });
});

describe("parseSettingsJson", () => {
  it("returns the parsed value", () => {
    expect(parseSettingsJson('{"autoClaim":false}')).toEqual({
      ok: true,
      value: { autoClaim: false },
    });
  });

  it("turns a syntax error into one translated sentence without the parser message", () => {
    expect(parseSettingsJson("{kaputt")).toEqual({
      ok: false,
      error: { key: "error.settings.import_invalid_json", detail: null },
    });
  });
});
