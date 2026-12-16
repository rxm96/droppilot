import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { initDemoShell, isDemoShell, reloadWhenSaved } from "./demoShell";

describe("initDemoShell", () => {
  it("follows the saved setting", async () => {
    await initDemoShell(async () => ({ demoMode: true }));
    expect(isDemoShell()).toBe(true);
    await initDemoShell(async () => ({ demoMode: false }));
    expect(isDemoShell()).toBe(false);
  });

  it("falls back to the real engine when settings cannot be read", async () => {
    await initDemoShell(async () => ({ demoMode: true }));
    await initDemoShell(() => Promise.reject(new Error("no settings")));
    expect(isDemoShell()).toBe(false);
  });
});

describe("reloadWhenSaved", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("waits until the new value is on disk", async () => {
    const saved = { demoMode: false };
    const reload = vi.fn();
    reloadWhenSaved(true, async () => ({ ...saved }), reload);
    await vi.advanceTimersByTimeAsync(250);
    expect(reload).not.toHaveBeenCalled();
    saved.demoMode = true;
    await vi.advanceTimersByTimeAsync(100);
    expect(reload).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1000);
    expect(reload).toHaveBeenCalledOnce();
  });

  it("does nothing after it was switched back", async () => {
    const reload = vi.fn();
    const stop = reloadWhenSaved(true, async () => ({ demoMode: false }), reload);
    await vi.advanceTimersByTimeAsync(50);
    stop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(reload).not.toHaveBeenCalled();
  });
});
