import { describe, expect, it, vi } from "vitest";
import { applySnapshotPatch, startEngineStore, type EngineSnapshot } from "./engineStore";

describe("applySnapshotPatch", () => {
  const current = { inventory: { status: "ready" }, watching: null } as unknown as EngineSnapshot;

  it("keeps the identity of parts that were not sent", () => {
    const next = applySnapshotPatch(current, { watching: { id: "x" } });
    expect(next.watching).toEqual({ id: "x" });
    expect(next.inventory).toBe(current.inventory);
  });

  it("ignores an empty answer", () => {
    expect(applySnapshotPatch(current, null)).toBe(current);
  });
});

describe("startEngineStore", () => {
  it("listens for changes before it loads the state", async () => {
    const calls: string[] = [];
    const invoke = vi.fn(async (command: string) => void calls.push(command));
    const listen = vi.fn(async (event: string) => {
      await Promise.resolve();
      calls.push(`listening ${event}`);
      return () => {};
    });
    startEngineStore(invoke, listen);
    await new Promise((r) => setTimeout(r, 0));
    expect(calls.indexOf("listening engine/snapshot")).toBeGreaterThanOrEqual(0);
    expect(calls.indexOf("engine_snapshot")).toBeGreaterThan(
      calls.indexOf("listening engine/snapshot"),
    );
  });
});

describe("snapshot received", () => {
  it("is false until the engine sent a state, then true", async () => {
    vi.resetModules();
    const fresh = await import("./engineStore");
    expect(fresh.isSnapshotReceived()).toBe(false);
    let resolveSnapshot: (value: unknown) => void = () => {};
    const invoke = vi.fn(
      (command: string) =>
        new Promise<unknown>((resolve) => {
          if (command === "engine_snapshot") resolveSnapshot = resolve;
        }),
    );
    const listen = vi.fn(async () => () => {});
    fresh.startEngineStore(invoke, listen);
    await new Promise((r) => setTimeout(r, 0));
    expect(fresh.isSnapshotReceived()).toBe(false);
    resolveSnapshot({ inventory: { status: "idle" } });
    await new Promise((r) => setTimeout(r, 0));
    expect(fresh.isSnapshotReceived()).toBe(true);
  });
});
