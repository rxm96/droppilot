// Where the app's data stands while it starts, loads or fails. Pure, no React.
//
// The engine's inventory is "idle" until its first fetch and again after a
// logout or an auth error, so "idle" alone does not tell "loading" from
// "signed out". These helpers combine it with the auth state and with whether
// the first engine snapshot has arrived at all.

import type { AuthState, ErrorInfo, InventoryState } from "@renderer/shared/types";

export type InventoryPhase = "loading" | "signed-out" | "ready" | "error";

/**
 * Drops data: ready / error once the engine has it; otherwise loading while
 * the session is signed in (or still being checked), else signed out.
 */
export function resolveInventoryPhase(input: {
  snapshotReceived: boolean;
  authStatus: AuthState["status"];
  demoMode: boolean;
  inventoryStatus: InventoryState["status"];
}): InventoryPhase {
  if (input.snapshotReceived && input.inventoryStatus === "ready") return "ready";
  if (input.snapshotReceived && input.inventoryStatus === "error") return "error";
  if (input.demoMode || input.authStatus === "ok" || input.authStatus === "checking") {
    return "loading";
  }
  return "signed-out";
}

export type TwitchNotice =
  /** The last fetch failed; the drops shown are from `since`. */
  | { kind: "stale"; since: number | null; error: ErrorInfo }
  /** The last fetch failed and there is nothing to show. */
  | { kind: "failed"; error: ErrorInfo };

/** A failed inventory fetch, as the notice the drops page and engine panel show. */
export function resolveTwitchNotice(
  inventory: InventoryState,
  fetchedAt: number | null,
): TwitchNotice | null {
  if (inventory.status !== "error") return null;
  const error: ErrorInfo = { code: inventory.code, message: inventory.message };
  if (inventory.items && inventory.items.length > 0) {
    return { kind: "stale", since: fetchedAt && fetchedAt > 0 ? fetchedAt : null, error };
  }
  return { kind: "failed", error };
}

export type NavAccount = "checking" | "name" | "sign-in" | "none";

/**
 * The nav's account slot: a placeholder while the session is checked or the
 * profile of a signed-in session loads, the name once known, else "sign in".
 */
export function resolveNavAccount(input: {
  authStatus: AuthState["status"];
  demoMode: boolean;
  profileStatus: "idle" | "loading" | "ready" | "error";
}): NavAccount {
  if (input.authStatus === "checking") return "checking";
  const linked = input.authStatus === "ok" || input.demoMode;
  if (!linked) return "sign-in";
  if (input.profileStatus === "ready") return "name";
  // Signed in, so never "sign in": a placeholder while the profile loads, and
  // nothing when it failed (the session itself is fine).
  return input.profileStatus === "error" ? "none" : "checking";
}
