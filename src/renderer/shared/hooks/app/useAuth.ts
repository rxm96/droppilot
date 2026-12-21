import { useEffect, useRef, useState } from "react";
import type { AuthState, LoginCode } from "@renderer/shared/types";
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

/** A login this window did not start (it was opened while one ran). */
export const FOUND_LOGIN = 0;

/** The code Rust sends (`auth/login-code`, `pendingLogin`); null for anything else. */
export function parseLoginCode(raw: unknown): LoginCode | null {
  if (!raw || typeof raw !== "object") return null;
  const { userCode, verificationUri, expiresAt } = raw as Record<string, unknown>;
  if (typeof userCode !== "string" || !userCode.trim()) return null;
  return {
    userCode,
    verificationUri: typeof verificationUri === "string" ? verificationUri : "",
    expiresAt: typeof expiresAt === "number" ? expiresAt : 0,
  };
}

/**
 * The result of the start-up session check. Only replaces "checking": a login
 * or an expiry that happened meanwhile wins. A login that runs shows its code.
 */
export const afterSessionCheck = (
  prev: AuthState,
  hasSession: boolean,
  pending: LoginCode | null = null,
): AuthState =>
  prev.status !== "checking"
    ? prev
    : pending
      ? { status: "pending", attempt: FOUND_LOGIN, code: pending }
      : hasSession
        ? { status: "ok" }
        : { status: "idle" };

/** The Twitch window is open: show its code (also for a login found running). */
export const withLoginCode = (prev: AuthState, code: LoginCode): AuthState =>
  prev.status === "pending" ? { ...prev, code } : { status: "pending", attempt: FOUND_LOGIN, code };

/**
 * The answer of `auth.login()` for `attempt`. Ignored once the user cancelled
 * or started another login: a cancel rejects only seconds later.
 */
export const afterLogin = (prev: AuthState, attempt: number, next: AuthState): AuthState =>
  prev.status === "pending" && prev.attempt === attempt ? next : prev;

/** Cancel goes back to signed out at once, without waiting for Rust. */
export const afterCancel = (prev: AuthState): AuthState =>
  prev.status === "pending" ? { status: "idle" } : prev;

/**
 * Rust says the login is over. Only a login found running needs this: one
 * this window started hears it from `auth.login()`, with the reason.
 */
export const afterLoginEnded = (prev: AuthState, hasSession: boolean): AuthState =>
  prev.status === "pending" && prev.attempt === FOUND_LOGIN
    ? hasSession
      ? { status: "ok" }
      : { status: "idle" }
    : prev;

const hasToken = (session: unknown): boolean =>
  Boolean((session as { accessToken?: unknown } | null)?.accessToken);

/** The engine found the session dead and already signed out in Rust. */
export const isSessionLost = (notice: EngineNotice): boolean =>
  notice.kind === "auth-error" && notice.loggedOut;

type AuthHook = {
  auth: AuthState;
  startLogin: () => Promise<void>;
  cancelLogin: () => void;
  showLoginWindow: () => void;
  logout: () => Promise<void>;
  markExpired: () => Promise<void>;
};

export function useAuth(): AuthHook {
  // "checking" until the stored session is read, so a signed-in start never
  // flashes "sign in" / "signed out".
  const [auth, setAuth] = useState<AuthState>({ status: "checking" });
  const lastAttempt = useRef(FOUND_LOGIN);

  useEffect(() => {
    // Listen first, then read: a code sent in between is not lost.
    const stop = window.appApi.auth.onLoginCode((raw) => {
      const code = parseLoginCode(raw);
      if (code) {
        setAuth((prev) => withLoginCode(prev, code));
        return;
      }
      window.appApi.auth.session().then(
        (session) => setAuth((prev) => afterLoginEnded(prev, hasToken(session))),
        () => setAuth((prev) => afterLoginEnded(prev, false)),
      );
    });
    window.appApi.auth.session().then(
      (session) =>
        setAuth((prev) =>
          afterSessionCheck(prev, hasToken(session), parseLoginCode(session?.pendingLogin)),
        ),
      () => setAuth((prev) => afterSessionCheck(prev, false)),
    );
    return stop;
  }, []);

  useEffect(
    () =>
      onEngineNotice((notice) => {
        if (isSessionLost(notice)) setAuth(toExpired);
      }),
    [],
  );

  const startLogin = async () => {
    const attempt = ++lastAttempt.current;
    setAuth({ status: "pending", attempt, code: null });
    try {
      await window.appApi.auth.login();
      setAuth((prev) => afterLogin(prev, attempt, { status: "ok" }));
    } catch (err) {
      const message = toAuthErrorMessage(err);
      setAuth((prev) => afterLogin(prev, attempt, { status: "error", message }));
    }
  };

  const cancelLogin = () => {
    setAuth(afterCancel);
    void window.appApi.auth.cancelLogin().catch(() => undefined);
  };

  const showLoginWindow = () => {
    void window.appApi.auth.showLoginWindow().catch(() => undefined);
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
    cancelLogin,
    showLoginWindow,
    logout,
    markExpired,
  };
}
