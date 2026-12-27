type ValueOf<T> = T[keyof T];

export const TWITCH_ERROR_CODES = {
  GQL_FAILED: "gql.failed",
  WATCH_MISSING_LOGIN: "watch.missing_login",
  WATCH_OFFLINE: "watch.offline",
  WATCH_MISSING_IDS: "watch.missing_ids",
  WATCH_PING_FAILED: "watch.ping_failed",
  GAME_SLUG_MISSING: "game.slug_missing",
  CLAIM_MISSING_ID: "claim.missing_id",
  CLAIM_FAILED: "claim.failed",
  PROFILE_FETCH_FAILED: "profile.fetch_failed",
} as const;

export const RENDERER_ERROR_CODES = {
  PROFILE_INVALID_RESPONSE: "profile.invalid_response",
  STATS_LOAD_FAILED: "stats.load_failed",
  STATS_RESET_FAILED: "stats.reset_failed",
} as const;

/** Why a login failed; the only values `auth_login` rejects with. */
export const AUTH_ERROR_CODES = {
  LOGIN_CANCELLED: "auth.login_cancelled",
  LOGIN_TIMED_OUT: "auth.login_timed_out",
  LOGIN_FAILED: "auth.login_failed",
} as const;

export const APP_ERROR_CODES = {
  ...TWITCH_ERROR_CODES,
  ...AUTH_ERROR_CODES,
  ...RENDERER_ERROR_CODES,
} as const;

export type AppErrorCode = ValueOf<typeof APP_ERROR_CODES>;

export function toErrorKey(code: string): string {
  return `error.${code}`;
}
