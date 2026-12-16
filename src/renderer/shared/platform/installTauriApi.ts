import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { startEngineStore } from "./engineStore";
import { createTauriApi, type InvokeFn, type ListenFn } from "./tauriBridge";

export function installTauriApi(): void {
  const invokeFn: InvokeFn = (command, args) => invoke(command, args);
  const listenFn: ListenFn = (event, handler) => listen(event, (e) => handler(e.payload));
  window.electronAPI = createTauriApi(invokeFn, listenFn);
  startEngineStore(invokeFn, listenFn);
}
