import { describe, expect, it } from "vitest";
import {
  isIpcAuthErrorResponse,
  isIpcErrorResponse,
  isTwitchProfile,
} from "@renderer/shared/utils/ipc";

describe("ipc guards", () => {
  it("accepts ipc error payloads", () => {
    expect(isIpcErrorResponse({ error: "nope" })).toBe(true);
    expect(isIpcAuthErrorResponse({ error: "auth", message: "bad" })).toBe(true);
  });

  it("rejects non-error payloads", () => {
    expect(isIpcErrorResponse({ message: "no error key" })).toBe(false);
    expect(isIpcAuthErrorResponse({ error: "nope" })).toBe(false);
  });

  it("validates twitch profiles", () => {
    const ok = { login: "foo", displayName: "Foo" };
    expect(isTwitchProfile(ok)).toBe(true);
    expect(isTwitchProfile({ displayName: "Foo" })).toBe(false);
  });
});
