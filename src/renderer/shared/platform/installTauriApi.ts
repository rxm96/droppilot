import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createTauriApi } from "./tauriBridge";

export function installTauriApi(): void {
  window.electronAPI = createTauriApi(
    (command, args) => invoke(command, args),
    (event, handler) => listen(event, (e) => handler(e.payload)),
  );
}
