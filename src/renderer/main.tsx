import React from "react";
import ReactDOM from "react-dom/client";
import App from "@renderer/App";
import { initUiPrefs } from "@renderer/shared/theme";
import { initDemoShell, isDemoShell } from "@renderer/shared/platform/demoShell";
import { isTauri } from "@renderer/shared/platform/appApi";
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

function Root({ onReady }: { onReady?: () => void }) {
  // Runs once the first render is in the DOM. Not requestAnimationFrame: the
  // Tauri window is still hidden here, and hidden pages get no frames.
  React.useEffect(() => onReady?.(), [onReady]);
  return <App />;
}

const render = (onReady?: () => void) =>
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <Root onReady={onReady} />
    </React.StrictMode>,
  );

if (isTauri()) {
  void import("@renderer/shared/platform/installAppApi").then(
    async ({ installAppApi, connectEngine, reportUiReady }) => {
      installAppApi();
      const settings = await window.appApi.settings.get().catch(() => null);
      initUiPrefs(settings);
      primeSettings(settings);
      await initDemoShell(async () => settings ?? { demoMode: false });
      connectEngine(isDemoShell());
      render(reportUiReady);
    },
  );
} else {
  initUiPrefs(null);
  render();
}
