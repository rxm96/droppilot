import React from "react";
import ReactDOM from "react-dom/client";
import App from "@renderer/App";
import { initUiPrefs } from "@renderer/shared/theme";
import {
  connectEngine,
  installAppApi,
  reportUiReady,
} from "@renderer/shared/platform/installAppApi";
import { initDemoShell, isDemoShell } from "@renderer/shared/platform/demoShell";
import { primeSettings } from "@renderer/shared/hooks/app/useSettingsStore";
import "./app.css";

// Stale keys: the removed warmup mode, and the old first-paint cache of the UI
// prefs (they live in settings.json).
try {
  for (const key of ["warmup-campaign-attempts", "theme", "accent", "fontPair"])
    window.localStorage.removeItem(`droppilot:${key}`);
} catch {
  /* storage unavailable — nothing to clean up */
}

function Root() {
  // Runs once the first render is in the DOM. Not requestAnimationFrame: the
  // Tauri window is still hidden here, and hidden pages get no frames.
  React.useEffect(reportUiReady, []);
  return <App />;
}

async function start() {
  installAppApi();
  const settings = await window.appApi.settings.get().catch(() => null);
  initUiPrefs(settings);
  primeSettings(settings);
  await initDemoShell(async () => settings ?? { demoMode: false });
  connectEngine(isDemoShell());
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <Root />
    </React.StrictMode>,
  );
}
void start();
