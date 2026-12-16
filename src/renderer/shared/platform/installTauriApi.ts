import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { startEngineStore } from "./engineStore";
import { createTauriApi, type InvokeFn, type ListenFn } from "./tauriBridge";

/** Tells Rust the UI is on the page, so it shows the window (hidden until then). */
export function reportUiReady(): void {
  void invoke("app_ui_ready");
}

export function installTauriApi(): void {
  const invokeFn: InvokeFn = (command, args) => invoke(command, args);
  const listenFn: ListenFn = (event, handler) => listen(event, (e) => handler(e.payload));
  window.electronAPI = createTauriApi(invokeFn, listenFn);
  startEngineStore(invokeFn, listenFn);
}
