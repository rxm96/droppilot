import { describe, expect, it } from "vitest";
import {
  isChannelTrackerStatus,
  isIpcAuthErrorResponse,
  isIpcErrorResponse,
  isStatsData,
  isTwitchProfile,
  isUserPubSubStatus,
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

  it("validates channel tracker status payloads", () => {
    const ok = {
      mode: "polling",
      state: "ok",
      lastRequestAt: null,
      lastSuccessAt: null,
      lastErrorAt: null,
      connectionState: "connected",
      requests: 2,
      failures: 0,
    };
    expect(isChannelTrackerStatus(ok)).toBe(true);
    expect(isChannelTrackerStatus({ ...ok, requests: "2" })).toBe(false);
  });

  it("validates twitch profiles", () => {
    const ok = { login: "foo", displayName: "Foo" };
    expect(isTwitchProfile(ok)).toBe(true);
    expect(isTwitchProfile({ displayName: "Foo" })).toBe(false);
  });

  it("validates user pubsub status payloads", () => {
    const ok = {
      state: "ok",
      connectionState: "connected",
      listening: true,
      reconnectAttempts: 0,
      lastMessageAt: null,
      lastErrorAt: null,
      events: 3,
      currentUserId: "1",
    };
    expect(isUserPubSubStatus(ok)).toBe(true);
    expect(isUserPubSubStatus({ ...ok, events: "3" })).toBe(false);
  });

  it("validates stats payloads", () => {
    const ok = {
      totalMinutes: 120,
      totalClaims: 2,
      lastReset: Date.now(),
      claimsByGame: { Game: 2 },
      daily: { "2026-05-29": { minutes: 12, claims: 1 } },
    };
    expect(isStatsData(ok)).toBe(true);
    expect(isStatsData({ ...ok, claimsByGame: { Game: "2" } })).toBe(false);
    // daily: empty object is valid
    expect(isStatsData({ ...ok, daily: {} })).toBe(true);
    // daily: string minutes is invalid
    expect(isStatsData({ ...ok, daily: { "2026-05-29": { minutes: "12", claims: 1 } } })).toBe(
      false,
    );
    // daily: missing entirely is invalid
    expect(isStatsData({ ...ok, daily: undefined })).toBe(false);
  });
});
