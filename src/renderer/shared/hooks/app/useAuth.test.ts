import { describe, expect, it } from "vitest";
import type { AuthState, LoginCode } from "@renderer/shared/types";
import {
  FOUND_LOGIN,
  afterCancel,
  afterLogin,
  afterLoginEnded,
  afterSessionCheck,
  isSessionLost,
  parseLoginCode,
  toAuthErrorMessage,
  toExpired,
  withLoginCode,
} from "./useAuth";

const code: LoginCode = {
  userCode: "WDJBMJHT",
  verificationUri: "https://www.twitch.tv/activate",
  expiresAt: 1_800_000,
};

describe("toExpired", () => {
  it("expires a signed-in or idle session", () => {
    expect(toExpired({ status: "ok" })).toEqual({ status: "expired" });
    expect(toExpired({ status: "idle" })).toEqual({ status: "expired" });
  });

  it("leaves a re-login in flight and an expired session alone", () => {
    const pending: AuthState = { status: "pending", attempt: 1, code: null };
    const expired = { status: "expired" } as const;
    expect(toExpired(pending)).toBe(pending);
    expect(toExpired(expired)).toBe(expired);
  });
});

describe("isSessionLost", () => {
  it("is true only for an auth error that signed out", () => {
    expect(isSessionLost({ kind: "auth-error", message: "x", loggedOut: true })).toBe(true);
    expect(isSessionLost({ kind: "auth-error", message: "x", loggedOut: false })).toBe(false);
    expect(isSessionLost({ kind: "watch-minute", game: "G" })).toBe(false);
  });
});

describe("afterSessionCheck", () => {
  it("resolves the start-up check to signed in or signed out", () => {
    expect(afterSessionCheck({ status: "checking" }, true)).toEqual({ status: "ok" });
    expect(afterSessionCheck({ status: "checking" }, false)).toEqual({ status: "idle" });
  });

  it("keeps a state that changed while the check ran", () => {
    const pending: AuthState = { status: "pending", attempt: 1, code: null };
    const expired = { status: "expired" } as const;
    expect(afterSessionCheck(pending, false)).toBe(pending);
    expect(afterSessionCheck(expired, true)).toBe(expired);
  });
});

describe("toAuthErrorMessage", () => {
  it("turns the code Rust rejects with into its i18n key", () => {
    expect(toAuthErrorMessage("auth.login_cancelled")).toBe("error.auth.login_cancelled");
    expect(toAuthErrorMessage("auth.login_timed_out")).toBe("error.auth.login_timed_out");
    expect(toAuthErrorMessage("auth.login_failed")).toBe("error.auth.login_failed");
  });

  it("reads anything else as a failed login, never as raw text", () => {
    expect(toAuthErrorMessage("Login abgebrochen (Fenster geschlossen).")).toBe(
      "error.auth.login_failed",
    );
    expect(toAuthErrorMessage(new Error("boom"))).toBe("error.auth.login_failed");
    expect(toAuthErrorMessage(undefined)).toBe("error.auth.login_failed");
  });
});

describe("parseLoginCode", () => {
  it("reads the code Rust sends", () => {
    expect(parseLoginCode({ ...code })).toEqual(code);
    expect(parseLoginCode({ userCode: "ABCD" })).toEqual({
      userCode: "ABCD",
      verificationUri: "",
      expiresAt: 0,
    });
  });

  it("is null for the end of a login and for anything odd", () => {
    expect(parseLoginCode(null)).toBeNull();
    expect(parseLoginCode(undefined)).toBeNull();
    expect(parseLoginCode("WDJBMJHT")).toBeNull();
    expect(parseLoginCode({ userCode: " " })).toBeNull();
    expect(parseLoginCode({ userCode: 42 })).toBeNull();
  });
});

describe("login flow", () => {
  const started: AuthState = { status: "pending", attempt: 2, code: null };

  it("shows the code once the Twitch window is open", () => {
    expect(withLoginCode(started, code)).toEqual({ status: "pending", attempt: 2, code });
  });

  it("picks up a login that runs when the window opens", () => {
    expect(afterSessionCheck({ status: "checking" }, false, code)).toEqual({
      status: "pending",
      attempt: FOUND_LOGIN,
      code,
    });
    expect(withLoginCode({ status: "idle" }, code)).toEqual({
      status: "pending",
      attempt: FOUND_LOGIN,
      code,
    });
  });

  it("takes the answer of the running attempt", () => {
    const pending = withLoginCode(started, code);
    expect(afterLogin(pending, 2, { status: "ok" })).toEqual({ status: "ok" });
    const failed: AuthState = { status: "error", message: "error.auth.login_timed_out" };
    expect(afterLogin(pending, 2, failed)).toBe(failed);
  });

  it("goes idle at once on cancel and ignores the late rejection", () => {
    const cancelled = afterCancel(withLoginCode(started, code));
    expect(cancelled).toEqual({ status: "idle" });
    const late: AuthState = { status: "error", message: "error.auth.login_cancelled" };
    expect(afterLogin(cancelled, 2, late)).toBe(cancelled);
  });

  it("ignores the answer of an earlier attempt", () => {
    const next: AuthState = { status: "pending", attempt: 3, code: null };
    const late: AuthState = { status: "error", message: "error.auth.login_cancelled" };
    expect(afterLogin(next, 2, late)).toBe(next);
  });

  it("leaves other states alone on cancel", () => {
    const ok: AuthState = { status: "ok" };
    expect(afterCancel(ok)).toBe(ok);
  });

  it("ends a found login by the stored session", () => {
    const found = afterSessionCheck({ status: "checking" }, false, code);
    expect(afterLoginEnded(found, true)).toEqual({ status: "ok" });
    expect(afterLoginEnded(found, false)).toEqual({ status: "idle" });
  });

  it("lets its own answer end a login this window started", () => {
    const pending = withLoginCode(started, code);
    expect(afterLoginEnded(pending, false)).toBe(pending);
    const idle: AuthState = { status: "idle" };
    expect(afterLoginEnded(idle, true)).toBe(idle);
  });
});
