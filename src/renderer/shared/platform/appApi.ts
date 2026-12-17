import type { AppApi } from "./appApiTypes";
import {
  applySettingsPatch,
  normalizeSettings,
  type AppSettings,
} from "../../../shared/settingsSchema";
import { loadReleaseHistory, type ReleaseCache } from "../../../shared/releaseHistory";
import { allowsPrereleaseBuilds } from "../../../shared/updateChannels";
import { normalizeReleaseNotes } from "../../../shared/updateNotes";

/**
 * Builds `window.appApi`, the UI's only way to the Rust side. Every channel maps to
 * a Tauri command of the same name in snake_case (`settings/get` → `settings_get`),
 * and the payload goes in as the single `payload` argument. Push events use the
 * channel names as they are (Tauri allows `/` in event names).
 */

export type InvokeFn = (command: string, args?: Record<string, unknown>) => Promise<unknown>;
export type ListenFn = (event: string, handler: (payload: unknown) => void) => Promise<() => void>;

/** `twitch/priorityPlan` → `twitch_priority_plan`. */
export function ipcChannelToCommand(channel: string): string {
  return channel
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[/-]/g, "_")
    .toLowerCase();
}

/** Synchronous unsubscribe for an async Tauri `listen` (it may resolve after the caller left). */
export function subscribe(
  listen: ListenFn,
  event: string,
  handler: (payload: unknown) => void,
): () => void {
  let stopped = false;
  let unlisten: (() => void) | null = null;
  void listen(event, handler).then((fn) => {
    if (stopped) fn();
    else unlisten = fn;
  });
  return () => {
    stopped = true;
    unlisten?.();
    unlisten = null;
  };
}

/**
 * Rust only stores the settings JSON, the schema rules run here. Saves are chained so read-modify-writes never overlap.
 */
export function createSettingsApi(invoke: InvokeFn) {
  let queue: Promise<unknown> = Promise.resolve();
  const load = async (): Promise<AppSettings> => normalizeSettings(await invoke("settings_read"));
  const save = (patch: unknown): Promise<AppSettings> => {
    const run = queue.then(async () => {
      const next = applySettingsPatch(await load(), patch);
      await invoke("settings_write", { settings: next });
      return next;
    });
    queue = run.catch(() => undefined);
    return run;
  };
  return { get: load, save, export: load, import: save };
}

/** Rust hands over GitHub's raw release body; the UI shows its user-facing part. */
function withUserNotes<T>(status: T): T {
  if (!status || typeof status !== "object" || !("releaseNotes" in status)) return status;
  return { ...status, releaseNotes: normalizeReleaseNotes(status.releaseNotes) };
}

type UpdateStatusHandler = Parameters<AppApi["app"]["onUpdateStatus"]>[0];

/** The update part of `window.appApi.app` (`src-tauri/src/app/updates.rs`). */
export function createUpdatesApi(
  invoke: InvokeFn,
  listen: ListenFn,
  getSettings: () => Promise<AppSettings>,
) {
  let cache: ReleaseCache = null;
  return {
    checkUpdates: async () => withUserNotes(await invoke("app_check_updates")),
    downloadUpdate: () => invoke("app_download_update"),
    installUpdate: () => invoke("app_install_update"),
    onUpdateStatus: (handler: UpdateStatusHandler) => {
      let live = false;
      let stopped = false;
      const deliver = (payload: unknown) =>
        handler(withUserNotes(payload) as Parameters<UpdateStatusHandler>[0]);
      const stop = subscribe(listen, "app/updateStatus", (payload) => {
        live = true;
        deliver(payload);
      });
      // The app also checks while no window is open: start from what it found.
      void invoke("app_update_status").then((last) => {
        if (last && !live && !stopped) deliver(last);
      });
      return () => {
        stopped = true;
        stop();
      };
    },
    releaseHistory: async () => {
      const { updateChannel } = await getSettings();
      const loaded = await loadReleaseHistory({
        allowPrerelease: allowsPrereleaseBuilds(updateChannel),
        cache,
        now: Date.now(),
        fetchImpl: async () => {
          const res = (await invoke("app_fetch_releases")) as { status: number; body: unknown };
          return {
            ok: res.status >= 200 && res.status < 300,
            status: res.status,
            json: async () => res.body,
          };
        },
      });
      cache = loaded.cache;
      return loaded.result;
    },
  };
}

export function createAppApi(invoke: InvokeFn, listen: ListenFn): AppApi {
  const call = (channel: string) => (payload?: unknown) =>
    invoke(ipcChannelToCommand(channel), payload === undefined ? {} : { payload });
  const on =
    <T>(event: string) =>
    (handler: (payload: T) => void) =>
      subscribe(listen, event, (payload) => handler(payload as T));
  const settings = createSettingsApi(invoke);

  return {
    openExternal: (url: string) => invoke("open_external", { url }),
    auth: {
      login: call("auth/login"),
      revalidate: call("auth/revalidate"),
      session: call("auth/session"),
      logout: call("auth/logout"),
    },
    twitch: {
      profile: call("twitch/profile"),
      inventory: call("twitch/inventory"),
      campaigns: call("twitch/campaigns"),
      priorityPlan: call("twitch/priorityPlan"),
      channels: call("twitch/channels"),
      trackerStatus: call("twitch/trackerStatus"),
      // Only the React engine of a demo window asks for this; the real tracker
      // belongs to the Rust engine and must keep its channels.
      trackerClearChannels: async () => ({ ok: true }),
      userPubSubStatus: call("twitch/userPubSubStatus"),
      debugEmitUserPubSubEvent: call("twitch/debugEmitUserPubSubEvent"),
      watch: call("twitch/watch"),
      dropProgress: call("twitch/dropProgress"),
      claimDrop: call("twitch/claimDrop"),
      onChannelsDiff: on("twitch/channelsDiff"),
      onUserPubSubEvent: on("twitch/userPubSubEvent"),
    },
    settings,
    stats: {
      get: call("stats/get"),
      save: call("stats/save"),
      bump: call("stats/bump"),
      reset: call("stats/reset"),
    },
    app: {
      windowControl: (action) => call("app/windowControl")({ action }),
      isMaximized: call("app/isMaximized"),
      onMaximizedChange: on("app/maximizedChange"),
      ...createUpdatesApi(invoke, listen, settings.get),
      getVersion: call("app/getVersion"),
      notify: call("app/notify"),
    },
    logs: {
      onMainLog: on("main-log"),
    },
    webhook: {
      send: (url: string, body: unknown) =>
        invoke("webhook_send", { url, body }) as Promise<{
          ok: boolean;
          status: number;
          error?: string;
        }>,
    },
  };
}

/** True inside the Tauri webview (Tauri 2 injects `__TAURI_INTERNALS__`). */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
