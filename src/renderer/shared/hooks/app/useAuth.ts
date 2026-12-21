import { useEffect, useState } from "react";
import type { AuthState } from "@renderer/shared/types";
import { onEngineNotice, type EngineNotice } from "@renderer/shared/platform/engineStore";
import { AUTH_ERROR_CODES, toErrorKey } from "../../../../shared/errorCodes";

const AUTH_CODES: readonly string[] = Object.values(AUTH_ERROR_CODES);

/**
 * The i18n key for a rejected login. Rust rejects with an `auth.login_*` code;
 * anything else (an unknown value, a JS error) reads as "login failed".
 */
export function toAuthErrorMessage(err: unknown): string {
  const code = typeof err === "string" ? err.trim() : "";
  return toErrorKey(AUTH_CODES.includes(code) ? code : AUTH_ERROR_CODES.LOGIN_FAILED);
}

/** "expired", unless a re-login is in flight or it is expired already. */
export const toExpired = (prev: AuthState): AuthState =>
  prev.status === "pending" || prev.status === "expired" ? prev : { status: "expired" };

/**
 * The result of the start-up session check. Only replaces "checking": a login
 * or an expiry that happened meanwhile wins.
 */
export const afterSessionCheck = (prev: AuthState, hasSession: boolean): AuthState =>
  prev.status !== "checking" ? prev : hasSession ? { status: "ok" } : { status: "idle" };

/** The engine found the session dead and already signed out in Rust. */
export const isSessionLost = (notice: EngineNotice): boolean =>
  notice.kind === "auth-error" && notice.loggedOut;

type AuthHook = {
  auth: AuthState;
  startLogin: () => Promise<void>;
  logout: () => Promise<void>;
  markExpired: () => Promise<void>;
};

export function useAuth(): AuthHook {
  // "checking" until the stored session is read, so a signed-in start never
  // flashes "sign in" / "signed out".
  const [auth, setAuth] = useState<AuthState>({ status: "checking" });

  useEffect(() => {
    window.appApi.auth.session().then(
      (session) => setAuth((prev) => afterSessionCheck(prev, Boolean(session?.accessToken))),
      () => setAuth((prev) => afterSessionCheck(prev, false)),
    );
  }, []);

  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (isSessionLost(notice)) setAuth(toExpired);
      }),
    [],
  );

  const startLogin = async () => {
    setAuth({ status: "pending" });
    try {
      await window.appApi.auth.login();
      setAuth({
        status: "ok",
      });
    } catch (err) {
      setAuth({
        status: "error",
        message: toAuthErrorMessage(err),
      });
    }
  };

  const logout = async () => {
    await window.appApi.auth.logout({ forgetWebLogin: true });
    setAuth({ status: "idle" });
  };

  const markExpired = async () => {
    // Clear the dead token server-side, but keep the dashboard mounted by moving
    // to a distinct "expired" state instead of "idle". Best-effort cleanup: even
    // if the backend logout rejects, still surface "expired" so the UI never gets
    // stuck on this auto-triggered error path. Never stomps an in-flight re-login
    // (pending) or an already-expired state.
    try {
      await window.appApi.auth.logout();
    } catch {
      // ignore — fall through to the state change below
    }
    setAuth(toExpired);
  };

  return {
    auth,
    startLogin,
    logout,
    markExpired,
  };
}
