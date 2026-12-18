import { describe, expect, it } from "vitest";
import { isSessionLost, toExpired } from "./useAuth";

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
