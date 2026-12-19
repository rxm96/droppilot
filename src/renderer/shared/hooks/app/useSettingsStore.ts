import { useCallback, useEffect, useRef, useState } from "react";
import { isDemoShell, useDemoShellSwitch } from "@renderer/shared/platform/demoShell";
import {
  SETTINGS_DEFAULTS,
  applySettingsPatch,
  automationResetPatch,
  normalizeSettings,
  type AppSettings,
  type SettingKey,
} from "../../../../shared/settingsSchema";

/** A failed settings action: a translated sentence plus the raw cause, if any. */
export type SettingsError = {
  /** i18n key of the sentence the user reads. */
  key: string;
  /** The untranslated cause (e.g. an OS error), shown smaller as a detail. */
  detail: string | null;
};

/** Turns a rejection (Error, plain string from Rust, anything else) into a SettingsError. */
export function toSettingsError(key: string, err: unknown): SettingsError {
  const raw = err instanceof Error ? err.message : typeof err === "string" ? err : "";
  const detail = raw.trim();
  return { key, detail: detail || null };
}

/** Parses the pasted settings JSON; a syntax error gets its own translated sentence. */
export function parseSettingsJson(
  text: string,
): { ok: true; value: unknown } | { ok: false; error: SettingsError } {
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch {
    return { ok: false, error: { key: "error.settings.import_invalid_json", detail: null } };
  }
}

/**
 * What the UI shows after a save failed: settings.json as it is now (the save
 * did not land), or, if that cannot be read either, the last settings that were
 * known to be saved. Never the optimistic value the user just clicked.
 */
export async function settingsAfterFailedSave(
  reload: () => Promise<AppSettings>,
  lastSaved: AppSettings,
): Promise<AppSettings> {
  try {
    return await reload();
  } catch {
    return lastSaved;
  }
}

/** settings.json as read before the first render (main.tsx); null if that failed. */
let primed: unknown = null;

/**
 * Hands the settings main.tsx already loaded to the store, so the first render
 * uses the saved language and lists instead of the defaults (no German flash
 * for English users).
 */
export function primeSettings(raw: unknown): void {
  primed = raw;
}

/** The store's first value: the primed settings, else the defaults. */
export function initialSettings(raw: unknown, demoShell: boolean): AppSettings {
  const base = raw && typeof raw === "object" ? normalizeSettings(raw) : SETTINGS_DEFAULTS;
  return { ...base, demoMode: demoShell };
}

/**
 * settings.json as the UI sees it. A save shows the new value at once and then
 * takes what the schema made of it (`appApi.settings.save` normalizes). If the
 * save fails, the value goes back to what is on disk and the error stays until
 * the next successful save, import or export.
 */
export function useSettingsStore() {
  const [settings, setSettings] = useState<AppSettings>(() =>
    initialSettings(primed, isDemoShell()),
  );
  useDemoShellSwitch(settings.demoMode);
  const [newGame, setNewGame] = useState<string>("");
  const [settingsJson, setSettingsJson] = useState<string>("");
  const [settingsInfo, setSettingsInfo] = useState<string | null>(null);
  const [settingsError, setSettingsError] = useState<SettingsError | null>(null);
  /** The last settings read from or written to disk. */
  const lastSaved = useRef<AppSettings>(settings);

  const show = useCallback((next: AppSettings) => {
    lastSaved.current = next;
    setSettings(next);
    setSettingsJson(JSON.stringify(next, null, 2));
  }, []);

  useEffect(() => {
    window.appApi.settings.get().then(show, (err: unknown) => {
      console.error("settings load failed", err);
      setSettingsError(toSettingsError("error.settings.load_failed", err));
    });
  }, [show]);

  const saveSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      setSettings((current) => applySettingsPatch(current, patch));
      try {
        show(await window.appApi.settings.save(patch));
        setSettingsError(null);
      } catch (err) {
        console.error("settings save failed", err);
        setSettingsError(toSettingsError("error.settings.save_failed", err));
        show(await settingsAfterFailedSave(() => window.appApi.settings.get(), lastSaved.current));
      }
    },
    [show],
  );

  const saveSetting = useCallback(
    <K extends SettingKey>(key: K, value: AppSettings[K]) =>
      saveSettings({ [key]: value } as Partial<AppSettings>),
    [saveSettings],
  );

  const resetAutomation = useCallback(() => saveSettings(automationResetPatch()), [saveSettings]);

  const exportSettings = async () => {
    try {
      const json = JSON.stringify(await window.appApi.settings.export(), null, 2);
      setSettingsJson(json);
      setSettingsInfo("settings.info.exported");
      setSettingsError(null);
      await navigator?.clipboard?.writeText?.(json).catch(() => undefined);
    } catch (err) {
      setSettingsError(toSettingsError("error.settings.export_failed", err));
    }
  };

  const importSettings = async () => {
    const parsed = parseSettingsJson(settingsJson);
    if (!parsed.ok) {
      setSettingsInfo(null);
      setSettingsError(parsed.error);
      return;
    }
    try {
      // The schema normalizes whatever was pasted (appApi.settings.import).
      show(await window.appApi.settings.import(parsed.value as Partial<AppSettings>));
      setSettingsInfo("settings.info.imported");
      setSettingsError(null);
    } catch (err) {
      setSettingsError(toSettingsError("error.settings.import_failed", err));
    }
  };

  const dismissSettingsError = useCallback(() => setSettingsError(null), []);

  // Success notes fade; errors stay until the next successful action.
  useEffect(() => {
    if (!settingsInfo) return;
    const id = window.setTimeout(() => setSettingsInfo(null), 8000);
    return () => window.clearTimeout(id);
  }, [settingsInfo]);

  return {
    settings,
    saveSettings,
    saveSetting,
    resetAutomation,
    newGame,
    setNewGame,
    settingsJson,
    setSettingsJson,
    exportSettings,
    importSettings,
    settingsInfo,
    settingsError,
    dismissSettingsError,
  };
}
