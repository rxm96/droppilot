import { describe, expect, it, vi } from "vitest";
import {
  createSettingsApi,
  createTauriApi,
  createUpdatesApi,
  ipcChannelToCommand,
  subscribe,
  type ListenFn,
} from "./tauriBridge";
import { SETTINGS_DEFAULTS } from "../../../shared/settingsSchema";

describe("ipcChannelToCommand", () => {
  it("maps Electron channels to snake_case commands", () => {
    expect(ipcChannelToCommand("settings/get")).toBe("settings_get");
    expect(ipcChannelToCommand("twitch/priorityPlan")).toBe("twitch_priority_plan");
    expect(ipcChannelToCommand("app/isMaximized")).toBe("app_is_maximized");
    expect(ipcChannelToCommand("twitch/debugEmitUserPubSubEvent")).toBe(
      "twitch_debug_emit_user_pub_sub_event",
    );
  });
});

describe("createTauriApi", () => {
  it("wraps payloads and leaves argument-free calls empty", async () => {
    const invoke = vi.fn().mockResolvedValue("ok");
    const api = createTauriApi(invoke, vi.fn());
    await api.stats.bump({ minutes: 1 });
    await api.app.windowControl("hide-to-tray");
    await api.openExternal("https://twitch.tv");
    expect(invoke.mock.calls).toEqual([
      ["stats_bump", { payload: { minutes: 1 } }],
      ["app_window_control", { payload: { action: "hide-to-tray" } }],
      ["open_external", { url: "https://twitch.tv" }],
    ]);
  });
});

describe("subscribe", () => {
  it("unlistens even when the caller leaves before listen resolves", async () => {
    const unlisten = vi.fn();
    let resolve: (fn: () => void) => void = () => {};
    const listen: ListenFn = () => new Promise((r) => (resolve = r));
    const stop = subscribe(listen, "app/updateStatus", () => {});
    stop();
    resolve(unlisten);
    await Promise.resolve();
    await Promise.resolve();
    expect(unlisten).toHaveBeenCalledOnce();
  });
});

describe("createSettingsApi", () => {
  it("normalizes on read and merges patches in order", async () => {
    let stored: unknown = { obeyPriority: true, priorityGames: "bad" };
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
      if (command === "settings_read") return stored;
      stored = args?.settings;
      return undefined;
    });
    const settings = createSettingsApi(invoke);
    const loaded = await settings.get();
    expect(loaded.obeyPriority).toBe(true);
    expect(loaded.priorityGames).toEqual(SETTINGS_DEFAULTS.priorityGames);
    await Promise.all([settings.save({ autoClaim: false }), settings.save({ autoSelect: false })]);
    expect(stored).toMatchObject({ obeyPriority: true, autoClaim: false, autoSelect: false });
  });
});

describe("createUpdatesApi", () => {
  const BODY = "## What's new for users\n\n- Faster\n\n## Full changelog\n\n- internal";
  const getSettings = async () => ({ ...SETTINGS_DEFAULTS, updateChannel: "stable" as const });
  const setup = (replies: Record<string, unknown>) => {
    const invoke = vi.fn(async (command: string) => replies[command]);
    let push: (payload: unknown) => void = () => {};
    const listen: ListenFn = async (_event, handler) => {
      push = handler;
      return () => {};
    };
    const api = createUpdatesApi(invoke, listen, getSettings);
    return { api, invoke, push: (payload: unknown) => push(payload) };
  };
  const settle = () => new Promise((r) => setTimeout(r, 0));

  it("shows only the user-facing notes of a found update", async () => {
    const { api } = setup({
      app_check_updates: { ok: true, status: "available", version: "5.0.0", releaseNotes: BODY },
    });
    expect(await api.checkUpdates()).toEqual({
      ok: true,
      status: "available",
      version: "5.0.0",
      releaseNotes: "- Faster",
    });
  });

  it("hands a new window what the app found while it was closed", async () => {
    const { api } = setup({ app_update_status: { status: "downloaded", version: "5.0.0" } });
    const handler = vi.fn();
    api.onUpdateStatus(handler);
    await settle();
    expect(handler.mock.calls).toEqual([[{ status: "downloaded", version: "5.0.0" }]]);
  });

  it("does not let the old status overwrite a live one", async () => {
    const { api, push } = setup({ app_update_status: { status: "available" } });
    const handler = vi.fn();
    api.onUpdateStatus(handler);
    push({ status: "downloading", percent: 1 });
    await settle();
    expect(handler.mock.calls).toEqual([[{ status: "downloading", percent: 1 }]]);
  });

  it("loads the release history through Rust, once", async () => {
    const release = { tag_name: "v5.0.0", published_at: "2026-12-16T00:00:00Z", body: BODY };
    const { api, invoke } = setup({ app_fetch_releases: { status: 200, body: [release] } });
    const first = await api.releaseHistory();
    expect(first).toMatchObject({ status: "ready", releases: [{ version: "5.0.0" }] });
    expect(await api.releaseHistory()).toEqual(first);
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("reports a GitHub error", async () => {
    const { api } = setup({ app_fetch_releases: { status: 403, body: null } });
    expect(await api.releaseHistory()).toEqual({ status: "error", message: "GitHub API 403" });
  });
});
