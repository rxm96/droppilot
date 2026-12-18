import { useCallback, useEffect, useState } from "react";
import type { StatsState } from "@renderer/shared/types";
import { isIpcErrorResponse, isStatsData } from "@renderer/shared/utils/ipc";
import { errorInfoFromIpc, errorInfoFromUnknown } from "@renderer/shared/utils/errors";
import { RENDERER_ERROR_CODES } from "../../../../shared/errorCodes";

type StatsHookOptions = {
  demoMode?: boolean;
};

export function useStats(options: StatsHookOptions = {}) {
  const demoMode = options.demoMode === true;
  const [stats, setStats] = useState<StatsState>({ status: "idle" });

  const loadStats = useCallback(async () => {
    setStats((prev) => (prev.status === "ready" ? prev : { status: "loading" }));
    try {
      const res: unknown = await window.appApi.stats.get();
      if (isIpcErrorResponse(res)) {
        const errInfo = errorInfoFromIpc(res, {
          code: RENDERER_ERROR_CODES.STATS_LOAD_FAILED,
          message: "Unable to load stats",
        });
        setStats({
          status: "error",
          message: errInfo.message ?? "Unable to load stats",
          code: errInfo.code,
        });
        return;
      }
      if (!isStatsData(res)) {
        setStats({
          status: "error",
          message: "Invalid stats response",
          code: RENDERER_ERROR_CODES.STATS_INVALID_RESPONSE,
        });
        return;
      }
      setStats({ status: "ready", data: res });
    } catch (err) {
      const errInfo = errorInfoFromUnknown(err, {
        code: RENDERER_ERROR_CODES.STATS_LOAD_FAILED,
        message: "Stats request failed",
      });
      setStats({
        status: "error",
        message: errInfo.message ?? "Stats request failed",
        code: errInfo.code,
      });
    }
  }, []);

  // Watch minutes and claims are counted in Rust; the demo counts nothing.
  const bumpStats = useCallback(
    async (_delta: {
      minutes?: number;
      claims?: number;
      lastDropTitle?: string;
      lastGame?: string;
    }) => {},
    [],
  );

  const resetStats = useCallback(async () => {
    if (demoMode) return;
    try {
      const res: unknown = await window.appApi.stats.reset();
      if (!isStatsData(res)) {
        setStats({
          status: "error",
          message: "Failed to reset stats",
          code: RENDERER_ERROR_CODES.STATS_RESET_FAILED,
        });
        return;
      }
      setStats({ status: "ready", data: res });
    } catch (err) {
      const errInfo = errorInfoFromUnknown(err, {
        code: RENDERER_ERROR_CODES.STATS_RESET_FAILED,
        message: "Failed to reset stats",
      });
      setStats({
        status: "error",
        message: errInfo.message ?? "Failed to reset stats",
        code: errInfo.code,
      });
    }
  }, [demoMode]);

  useEffect(() => {
    void loadStats();
  }, [loadStats]);

  return {
    stats,
    loadStats,
    bumpStats,
    resetStats,
  };
}
