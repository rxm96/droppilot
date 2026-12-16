import React from "react";
import ReactDOM from "react-dom/client";
import App from "@renderer/App";
import { initTheme, initAccent, initFontPair } from "@renderer/shared/theme";
import { initDemoShell } from "@renderer/shared/platform/demoShell";
import { isTauri } from "@renderer/shared/platform/tauriBridge";
import "./app.css";

initTheme();
// Apply stored accent override (if any) before first paint so the UI doesn't
// flash the default violet before swapping to the user's chosen color.
initAccent();
// Apply stored font-pair override before first paint to avoid a font swap
// after the app renders. No-op for the default pair (pro-console).
initFontPair();

// The removed warmup mode cached per-campaign attempts here; drop the stale key.
try {
  window.localStorage.removeItem("droppilot:warmup-campaign-attempts");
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
  // Tauri shell: the same API shape as Electron's preload, backed by Rust commands.
  void import("@renderer/shared/platform/installTauriApi").then(
    async ({ installTauriApi, reportUiReady }) => {
      installTauriApi();
      await initDemoShell(window.electronAPI.settings.get);
      render(reportUiReady);
    },
  );
} else {
  render();
}
