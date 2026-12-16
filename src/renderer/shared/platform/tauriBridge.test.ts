import { describe, expect, it, vi } from "vitest";
import { createTauriApi, ipcChannelToCommand, subscribe, type ListenFn } from "./tauriBridge";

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
    await api.settings.get();
    await api.stats.bump({ minutes: 1 });
    await api.app.windowControl("hide-to-tray");
    await api.openExternal("https://twitch.tv");
    expect(invoke.mock.calls).toEqual([
      ["settings_get", {}],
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
