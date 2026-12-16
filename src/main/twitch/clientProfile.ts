// Which Twitch client a session talks as. A token only works with the client
// id it was issued to, so the id is stored with the session and every request
// for that session uses it.
//
// Since December 2026 Twitch rejects the Android app client on the device-code
// endpoint ("invalid client"), so new logins use the TV client. Sessions saved
// before that carry no clientId and were issued to the Android client: they
// keep using it, so existing users stay logged in.

export const TWITCH_ANDROID_CLIENT_ID = "kd1unb4b3q4t58fwlpcbzcbnm76a8fp";
export const TWITCH_TV_CLIENT_ID = "ue6666qo983tsx6so1t0vnawi233wa";
export const TWITCH_WEB_CLIENT_ID = "kimne78kx3ncx6brgo4mv6wki5h1ko";

export const TWITCH_TV_USER_AGENT =
  "Mozilla/5.0 (Linux; Android 7.1; Smart Box C1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";

export type TwitchClientProfile = {
  clientId: string;
  userAgent: string;
  /** Only the web client needs a Client-Integrity token for GQL. */
  requiresIntegrity: boolean;
};

export type ClientProfileEnv = {
  /** TWITCH_CLIENT_ID override. */
  clientIdOverride?: string;
  /** TWITCH_WEB_USER_AGENT override. */
  userAgentOverride?: string;
  /** User agent used for the Android client (and any other non-TV client). */
  androidUserAgent: string;
};

/** Client id a new login requests its token for. */
export function loginClientId(env: Pick<ClientProfileEnv, "clientIdOverride">): string {
  return env.clientIdOverride || TWITCH_TV_CLIENT_ID;
}

export function profileForClientId(clientId: string, env: ClientProfileEnv): TwitchClientProfile {
  const defaultUserAgent =
    clientId === TWITCH_TV_CLIENT_ID ? TWITCH_TV_USER_AGENT : env.androidUserAgent;
  return {
    clientId,
    userAgent: env.userAgentOverride || defaultUserAgent,
    requiresIntegrity: clientId === TWITCH_WEB_CLIENT_ID,
  };
}

/** Profile for a stored session; sessions without a clientId are Android-era. */
export function profileForSession(
  session: { clientId?: string } | null | undefined,
  env: ClientProfileEnv,
): TwitchClientProfile {
  const clientId = session?.clientId || env.clientIdOverride || TWITCH_ANDROID_CLIENT_ID;
  return profileForClientId(clientId, env);
}

/**
 * The page the login window opens. The TV client's verification_uri carries
 * no code, which made Twitch ask the user to type one; prefill it.
 */
export function activationUrl(
  verificationUri: string | undefined,
  userCode: string | undefined,
  fallback: string,
): string {
  let url: URL;
  try {
    url = new URL(verificationUri || fallback);
  } catch {
    url = new URL(fallback);
  }
  if (userCode && !url.searchParams.has("device-code")) {
    url.searchParams.set("device-code", userCode);
  }
  return url.toString();
}
