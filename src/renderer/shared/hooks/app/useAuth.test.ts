import { describe, expect, it } from "vitest";
import { afterSessionCheck, isSessionLost, toAuthErrorMessage, toExpired } from "./useAuth";

describe("toExpired", () => {
  it("expires a signed-in or idle session", () => {
    expect(toExpired({ status: "ok" })).toEqual({ status: "expired" });
    expect(toExpired({ status: "idle" })).toEqual({ status: "expired" });
  });

  it("leaves a re-login in flight and an expired session alone", () => {
    const pending = { status: "pending" } as const;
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
    const pending = { status: "pending" } as const;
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
