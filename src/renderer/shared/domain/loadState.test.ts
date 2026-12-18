import { describe, expect, it } from "vitest";
import type { InventoryItem } from "@renderer/shared/types";
import { resolveInventoryPhase, resolveNavAccount, resolveTwitchNotice } from "./loadState";

const base = {
  snapshotReceived: true,
  authStatus: "ok" as const,
  demoMode: false,
  inventoryStatus: "idle" as const,
};

describe("resolveInventoryPhase", () => {
  it("is loading while a signed-in inventory is still idle", () => {
    expect(resolveInventoryPhase(base)).toBe("loading");
  });

  it("is loading while the session is being checked", () => {
    expect(resolveInventoryPhase({ ...base, authStatus: "checking" })).toBe("loading");
  });

  it("is loading before the first snapshot, even if a stale status says ready", () => {
    expect(
      resolveInventoryPhase({ ...base, snapshotReceived: false, inventoryStatus: "ready" }),
    ).toBe("loading");
  });

  it("is signed out when idle without a session", () => {
    for (const authStatus of ["idle", "pending", "error", "expired"] as const) {
      expect(resolveInventoryPhase({ ...base, authStatus })).toBe("signed-out");
    }
  });

  it("is signed out before the first snapshot when the session is known to be gone", () => {
    expect(resolveInventoryPhase({ ...base, snapshotReceived: false, authStatus: "idle" })).toBe(
      "signed-out",
    );
  });

  it("follows ready and error once the engine has data", () => {
    expect(resolveInventoryPhase({ ...base, inventoryStatus: "ready" })).toBe("ready");
    expect(resolveInventoryPhase({ ...base, inventoryStatus: "error" })).toBe("error");
    // An expired session keeps showing what it had.
    expect(
      resolveInventoryPhase({ ...base, authStatus: "expired", inventoryStatus: "ready" }),
    ).toBe("ready");
  });

  it("treats demo mode as signed in", () => {
    expect(resolveInventoryPhase({ ...base, authStatus: "idle", demoMode: true })).toBe("loading");
  });
});

describe("resolveTwitchNotice", () => {
  const item = { id: "a" } as InventoryItem;

  it("is null unless the inventory failed", () => {
    expect(resolveTwitchNotice({ status: "idle" }, null)).toBeNull();
    expect(resolveTwitchNotice({ status: "ready", items: [item] }, 5)).toBeNull();
  });

  it("is stale with the time of the drops still shown", () => {
    expect(
      resolveTwitchNotice(
        { status: "error", message: "timeout", code: "gql.failed", items: [item] },
        1000,
      ),
    ).toEqual({ kind: "stale", since: 1000, error: { code: "gql.failed", message: "timeout" } });
    expect(resolveTwitchNotice({ status: "error", message: "x", items: [item] }, 0)).toMatchObject({
      kind: "stale",
      since: null,
    });
  });

  it("is failed when nothing is left to show", () => {
    expect(resolveTwitchNotice({ status: "error", message: "x", items: [] }, 1000)).toEqual({
      kind: "failed",
      error: { code: undefined, message: "x" },
    });
  });
});

describe("resolveNavAccount", () => {
  it("shows a placeholder while the session is checked", () => {
    expect(
      resolveNavAccount({ authStatus: "checking", demoMode: false, profileStatus: "idle" }),
    ).toBe("checking");
  });

  it("never offers sign in to a signed-in session whose profile is loading", () => {
    expect(resolveNavAccount({ authStatus: "ok", demoMode: false, profileStatus: "idle" })).toBe(
      "checking",
    );
    expect(resolveNavAccount({ authStatus: "ok", demoMode: false, profileStatus: "loading" })).toBe(
      "checking",
    );
    expect(resolveNavAccount({ authStatus: "ok", demoMode: false, profileStatus: "error" })).toBe(
      "none",
    );
  });

  it("shows the name once the profile is there", () => {
    expect(resolveNavAccount({ authStatus: "ok", demoMode: false, profileStatus: "ready" })).toBe(
      "name",
    );
    expect(resolveNavAccount({ authStatus: "idle", demoMode: true, profileStatus: "ready" })).toBe(
      "name",
    );
  });

  it("offers sign in when signed out", () => {
    for (const authStatus of ["idle", "pending", "error", "expired"] as const) {
      expect(resolveNavAccount({ authStatus, demoMode: false, profileStatus: "idle" })).toBe(
        "sign-in",
      );
    }
  });
});
