import { useCallback, useRef } from "react";
import { logWarn } from "@renderer/shared/utils/logger";

type Params = {
  fetchInventory: () => Promise<void>;
  isLinked: boolean;
  markExpired: () => Promise<void>;
};

export type AuthErrorTracker = { count: number; lastAt: number };

const AUTH_ERROR_WINDOW_MS = 2 * 60_000;
const AUTH_ERROR_MAX_SOFT = 1;

export const updateAuthErrorTracker = (
  tracker: AuthErrorTracker,
  now: number,
  windowMs: number,
): AuthErrorTracker => {
  const isStale = now - tracker.lastAt > windowMs;
  const nextCount = (isStale ? 0 : tracker.count) + 1;
  return { count: nextCount, lastAt: now };
};

export const shouldLogoutForAuthError = ({
  token,
  expiresAt,
  now,
  maxSoft,
  count,
}: {
  token: string;
  expiresAt: number;
  now: number;
  maxSoft: number;
  count: number;
}): boolean => {
  const expired = expiresAt > 0 && expiresAt <= now;
  return !token || expired || count > maxSoft;
};

export function useWatchingActions({ fetchInventory, isLinked, markExpired }: Params) {
  const authErrorRef = useRef<AuthErrorTracker>({ count: 0, lastAt: 0 });
  const revalidateInFlightRef = useRef<Promise<unknown> | null>(null);

  const handleAuthError = useCallback(
    (message?: string) => {
      if (!isLinked) return;
      logWarn("auth: invalid", { message });
      const now = Date.now();
      const nextTracker = updateAuthErrorTracker(authErrorRef.current, now, AUTH_ERROR_WINDOW_MS);
      authErrorRef.current = nextTracker;

      void (async () => {
        type RevalidateResponse = { ok?: boolean; status?: string };
        const session = await window.appApi.auth.session().catch(() => null);
        const token = session?.accessToken?.trim?.() ?? "";
        const expiresAt = typeof session?.expiresAt === "number" ? session.expiresAt : 0;
        let revalidateResult: RevalidateResponse | null = null;
        try {
          if (!revalidateInFlightRef.current) {
            revalidateInFlightRef.current =
              window.appApi.auth.revalidate?.().catch(() => null) ?? null;
          }
          revalidateResult = revalidateInFlightRef.current
            ? ((await revalidateInFlightRef.current) as RevalidateResponse | null)
            : null;
        } finally {
          revalidateInFlightRef.current = null;
        }
        if (revalidateResult?.ok) {
          authErrorRef.current = { count: 0, lastAt: 0 };
          logWarn("auth: session revalidated", { status: revalidateResult.status });
          return;
        }

        const revalidateStatus =
          revalidateResult && typeof revalidateResult.status === "string"
            ? (revalidateResult.status as string)
            : null;
        const fatalRevalidate =
          revalidateStatus === "missing_token" ||
          revalidateStatus === "unauthorized" ||
          revalidateStatus === "refresh_unavailable" ||
          revalidateStatus === "refresh_failed";
        const shouldLogout = shouldLogoutForAuthError({
          token,
          expiresAt,
          now: Date.now(),
          maxSoft: AUTH_ERROR_MAX_SOFT,
          count: nextTracker.count,
        });
        if (fatalRevalidate || shouldLogout) {
          void markExpired();
          return;
        }
        logWarn("auth: transient error, keeping session", {
          message,
          expiresAt,
          revalidateStatus,
        });
      })();
    },
    [isLinked, markExpired],
  );

  const handleFetchInventory = useCallback(() => {
    void fetchInventory();
  }, [fetchInventory]);

  return {
    handleAuthError,
    handleFetchInventory,
  };
}
