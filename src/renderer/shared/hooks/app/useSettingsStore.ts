import { useCallback, useEffect, useState } from "react";
import { isDemoShell, useDemoShellSwitch } from "@renderer/shared/platform/demoShell";
import { isTauri } from "@renderer/shared/platform/appApi";
import {
  SETTINGS_DEFAULTS,
  applySettingsPatch,
  automationResetPatch,
  normalizeSettings,
  type AppSettings,
  type SettingKey,
} from "../../../../shared/settingsSchema";

const toErrorMessage = (err: unknown, fallbackKey: string): string =>
  err instanceof Error && err.message ? err.message : fallbackKey;

/** settings.json as read before the first render (main.tsx); null in a plain browser. */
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
 * takes what the schema made of it (`appApi.settings.save` normalizes).
 */
export function useSettingsStore() {
  const [settings, setSettings] = useState<AppSettings>(() =>
    initialSettings(primed, isDemoShell()),
  );
  useDemoShellSwitch(isTauri(), settings.demoMode);
  const [newGame, setNewGame] = useState<string>("");
  const [settingsJson, setSettingsJson] = useState<string>("");
  const [settingsInfo, setSettingsInfo] = useState<string | null>(null);
  const [settingsError, setSettingsError] = useState<string | null>(null);

  const show = useCallback((next: AppSettings) => {
    setSettings(next);
    setSettingsJson(JSON.stringify(next, null, 2));
  }, []);

  useEffect(() => {
    window.appApi.settings.get().then(show, (err: unknown) => {
      console.error("settings load failed", err);
      setSettingsError(toErrorMessage(err, "error.settings.load_failed"));
    });
  }, [show]);

  const saveSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      setSettings((current) => applySettingsPatch(current, patch));
      try {
        show(await window.appApi.settings.save(patch));
      } catch (err) {
        setSettingsError(toErrorMessage(err, "error.settings.save_failed"));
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
      setSettingsError(toErrorMessage(err, "error.settings.export_failed"));
    }
  };

  const importSettings = async () => {
    try {
      show(await window.appApi.settings.import(JSON.parse(settingsJson)));
      setSettingsInfo("settings.info.imported");
      setSettingsError(null);
    } catch (err) {
      setSettingsError(toErrorMessage(err, "error.settings.import_failed"));
    }
  };

  useEffect(() => {
    if (!settingsInfo && !settingsError) return;
    const id = window.setTimeout(() => {
      setSettingsInfo(null);
      setSettingsError(null);
    }, 8000);
    return () => window.clearTimeout(id);
  }, [settingsInfo, settingsError]);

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
  };
}
