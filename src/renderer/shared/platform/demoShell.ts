import { useEffect } from "react";

/**
 * Demo mode in the Tauri app. The Rust engine knows no demo data, so a demo
 * window runs the React engine on the sample data (as in Electron) while Rust
 * keeps farming for real. Which engine a window uses is fixed for its lifetime
 * (hook order must not change), so switching demo mode reloads the window.
 */
let demoShell = false;

type GetSettings = () => Promise<{ demoMode: boolean }>;

/** Called once before the first render of a Tauri window. */
export async function initDemoShell(getSettings: GetSettings): Promise<void> {
  try {
    demoShell = (await getSettings()).demoMode === true;
  } catch {
    demoShell = false;
  }
}

export function isDemoShell(): boolean {
  return demoShell;
}

const RETRY_MS = 100;

/**
 * Reloads once the changed setting is saved. A reload right away could cut off
 * the save, and the window would come back in the old mode.
 */
export function reloadWhenSaved(
  demoMode: boolean,
  getSettings: GetSettings,
  reload: () => void,
): () => void {
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const check = async () => {
    const saved = await getSettings().catch(() => null);
    if (stopped) return;
    if (saved?.demoMode === demoMode) reload();
    else timer = setTimeout(() => void check(), RETRY_MS);
  };
  void check();
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

/** `active` is false in Electron, where demo mode needs no reload. */
export function useDemoShellSwitch(active: boolean, demoMode: boolean): void {
  useEffect(() => {
    if (!active || demoMode === isDemoShell()) return;
    return reloadWhenSaved(demoMode, window.electronAPI.settings.get, () =>
      window.location.reload(),
    );
  }, [active, demoMode]);
}
