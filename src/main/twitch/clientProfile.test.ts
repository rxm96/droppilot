import { describe, expect, it } from "vitest";
import {
  TWITCH_ANDROID_CLIENT_ID,
  TWITCH_TV_CLIENT_ID,
  TWITCH_TV_USER_AGENT,
  TWITCH_WEB_CLIENT_ID,
  activationUrl,
  loginClientId,
  profileForSession,
} from "./clientProfile";

const env = { androidUserAgent: "Dalvik/2.1.0 test" };

describe("loginClientId", () => {
  it("logs in with the TV client by default", () => {
    expect(loginClientId({})).toBe(TWITCH_TV_CLIENT_ID);
  });

  it("respects the env override", () => {
    expect(loginClientId({ clientIdOverride: "custom" })).toBe("custom");
  });
});

describe("profileForSession", () => {
  it("keeps sessions saved before the switch on the Android client", () => {
    const profile = profileForSession({}, env);
    expect(profile.clientId).toBe(TWITCH_ANDROID_CLIENT_ID);
    expect(profile.userAgent).toBe(env.androidUserAgent);
    expect(profile.requiresIntegrity).toBe(false);
  });

  it("uses the client a session was issued to, with its matching user agent", () => {
    const profile = profileForSession({ clientId: TWITCH_TV_CLIENT_ID }, env);
    expect(profile.clientId).toBe(TWITCH_TV_CLIENT_ID);
    expect(profile.userAgent).toBe(TWITCH_TV_USER_AGENT);
  });

  it("a stored clientId wins over the env override", () => {
    const profile = profileForSession(
      { clientId: TWITCH_TV_CLIENT_ID },
      { ...env, clientIdOverride: "other" },
    );
    expect(profile.clientId).toBe(TWITCH_TV_CLIENT_ID);
  });

  it("the user agent override applies to every client", () => {
    const profile = profileForSession(
      { clientId: TWITCH_TV_CLIENT_ID },
      { ...env, userAgentOverride: "UA" },
    );
    expect(profile.userAgent).toBe("UA");
  });

  it("only the web client requires integrity", () => {
    expect(profileForSession({ clientId: TWITCH_WEB_CLIENT_ID }, env).requiresIntegrity).toBe(true);
    expect(profileForSession(null, env).requiresIntegrity).toBe(false);
  });
});

describe("activationUrl", () => {
  const fallback = "https://www.twitch.tv/activate";

  it("prefills the code when Twitch leaves it out", () => {
    expect(activationUrl("https://www.twitch.tv/activate", "ABCD1234", fallback)).toBe(
      "https://www.twitch.tv/activate?device-code=ABCD1234",
    );
  });

  it("keeps a code Twitch already put in", () => {
    expect(
      activationUrl("https://www.twitch.tv/activate?device-code=XYZ", "ABCD1234", fallback),
    ).toBe("https://www.twitch.tv/activate?device-code=XYZ");
  });

  it("falls back to the activate page", () => {
    expect(activationUrl(undefined, "ABCD1234", fallback)).toBe(
      "https://www.twitch.tv/activate?device-code=ABCD1234",
    );
    expect(activationUrl("not a url", undefined, fallback)).toBe(fallback);
  });
});
