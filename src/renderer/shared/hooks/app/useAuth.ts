import { useEffect, useState } from "react";
import type { AuthState } from "@renderer/shared/types";
import { onEngineNotice, type EngineNotice } from "@renderer/shared/platform/engineStore";

const AUTH_LOGIN_CANCELLED_KEY = "error.auth.login_cancelled";
const AUTH_LOGIN_FAILED_KEY = "error.auth.login_failed";

function toAuthErrorMessage(err: unknown): string {
  if (err instanceof Error) {
    const message = err.message?.trim();
    if (!message) return AUTH_LOGIN_FAILED_KEY;
    const normalized = message.toLowerCase();
    if (normalized === "login was cancelled" || normalized === "login was canceled") {
      return AUTH_LOGIN_CANCELLED_KEY;
    }
    return message;
  }
  return AUTH_LOGIN_CANCELLED_KEY;
}

/** "expired", unless a re-login is in flight or it is expired already. */
export const toExpired = (prev: AuthState): AuthState =>
  prev.status === "pending" || prev.status === "expired" ? prev : { status: "expired" };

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
  const [auth, setAuth] = useState<AuthState>({ status: "idle" });

  const loadSession = async () => {
    const session = await window.appApi.auth.session();
    if (!session?.accessToken) {
      setAuth({ status: "idle" });
      return;
    }
    setAuth({
      status: "ok",
    });
  };

  useEffect(() => {
    loadSession();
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
