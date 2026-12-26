import { describe, expect, it, vi } from "vitest";
import { IDLE_TIMEOUT_MS, preloadAll, whenIdle } from "./preload";

describe("preloadAll", () => {
  it("starts every loader", async () => {
    const a = vi.fn(() => Promise.resolve());
    const b = vi.fn(() => Promise.resolve());
    preloadAll([a, b]);
    await Promise.resolve();
    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
  });

  it("keeps going when a loader fails or throws", async () => {
    const rejects = vi.fn(() => Promise.reject(new Error("offline")));
    const throws = vi.fn((): Promise<unknown> => {
      throw new Error("broken");
    });
    const ok = vi.fn(() => Promise.resolve());
    expect(() => preloadAll([rejects, throws, ok])).not.toThrow();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(ok).toHaveBeenCalledTimes(1);
  });
});

describe("whenIdle", () => {
  it("uses the idle callback with a timeout and can cancel it", () => {
    const host = {
      requestIdleCallback: vi.fn(() => 7),
      cancelIdleCallback: vi.fn(),
      setTimeout: vi.fn(),
      clearTimeout: vi.fn(),
    };
    const task = vi.fn();
    const cancel = whenIdle(task, host);
    expect(host.requestIdleCallback).toHaveBeenCalledWith(task, { timeout: IDLE_TIMEOUT_MS });
    expect(host.setTimeout).not.toHaveBeenCalled();
    cancel();
    expect(host.cancelIdleCallback).toHaveBeenCalledWith(7);
  });

  it("falls back to a timer where there is no idle callback", () => {
    const host = { setTimeout: vi.fn(() => 3), clearTimeout: vi.fn() };
    const task = vi.fn();
    const cancel = whenIdle(task, host);
    expect(host.setTimeout).toHaveBeenCalledWith(task, 0);
    cancel();
    expect(host.clearTimeout).toHaveBeenCalledWith(3);
  });
});
