import { useCallback, useEffect, useState } from "react";
import type { StatsData, StatsState } from "@renderer/shared/types";
import { errorInfoFromUnknown } from "@renderer/shared/utils/errors";
import { RENDERER_ERROR_CODES, type AppErrorCode } from "../../../../shared/errorCodes";

type StatsHookOptions = {
  demoMode?: boolean;
};

function errorState(err: unknown, code: AppErrorCode, message: string): StatsState {
  const info = errorInfoFromUnknown(err, { code, message });
  return { status: "error", message: info.message ?? message, code: info.code };
}

// Both commands answer with stats that Rust has normalized (`app/stats.rs`) or
// reject, so the answer is not checked again here.
export function useStats(options: StatsHookOptions = {}) {
  const demoMode = options.demoMode === true;
  const [stats, setStats] = useState<StatsState>({ status: "idle" });

  const loadStats = useCallback(async () => {
    setStats((prev) => (prev.status === "ready" ? prev : { status: "loading" }));
    try {
      const data: StatsData = await window.appApi.stats.get();
      setStats({ status: "ready", data });
    } catch (err) {
      setStats(errorState(err, RENDERER_ERROR_CODES.STATS_LOAD_FAILED, "Stats request failed"));
    }
  }, []);

  const resetStats = useCallback(async () => {
    if (demoMode) return;
    try {
      const data: StatsData = await window.appApi.stats.reset();
      setStats({ status: "ready", data });
    } catch (err) {
      setStats(errorState(err, RENDERER_ERROR_CODES.STATS_RESET_FAILED, "Failed to reset stats"));
    }
  }, [demoMode]);

  useEffect(() => {
    void loadStats();
  }, [loadStats]);

  return {
    stats,
    loadStats,
    resetStats,
  };
}
