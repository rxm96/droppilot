import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { useInterval } from "@renderer/shared/hooks/useInterval";
import { useI18n } from "@renderer/shared/i18n";
import type { DebugSnapshot } from "@renderer/shared/hooks/app/useDebugSnapshot";
import type { InventoryState, UserPubSubConnectionState } from "@renderer/shared/types";
import { Copy } from "@renderer/shared/lib/icons";
import { Button } from "@renderer/shared/components/ui/button";
import {
  LOG_LIMIT,
  clearLogBuffer,
  getLogBuffer,
  pushLog,
  subscribeLogs,
  type LogEntry,
} from "@renderer/shared/utils/logStore";
import { resetPerfStore } from "@renderer/shared/utils/perfStore";
import {
  ALL_LEVELS,
  LOG_WINDOW_STEP,
  SEARCH_LOG_WINDOW,
  buildDebugReport,
  redactSnapshotForReport,
  summarizeTrackerShards,
  groupStructuredRows,
  parseTimeValue,
  structureLogEntry,
  type LevelCounts,
  type LevelFilter,
  type SummaryTone,
} from "./debugHelpers";
import { DebugStatusStrip, type DebugStatusCell } from "./DebugStatusStrip";
import { DebugRuntimePanel, type DebugFact } from "./DebugRuntimePanel";
import { DebugLogPanel } from "./DebugLogPanel";
import { DebugAdvancedPanel } from "./DebugAdvancedPanel";

/** The engine pings the watched stream every 20 s (`engine/stall.rs`). */
const WATCH_INTERVAL_MS = 20_000;

type DebugViewProps = {
  snapshot: DebugSnapshot;
};

export function DebugView({ snapshot }: DebugViewProps) {
  const { t, language } = useI18n();
  const [logs, setLogs] = useState<LogEntry[]>(() => getLogBuffer());
  const [paused, setPaused] = useState(false);
  const [autoScroll, setAutoScroll] = useState(true);
  const [copied, setCopied] = useState(false);
  const [reportCopied, setReportCopied] = useState(false);
  const [query, setQuery] = useState("");
  const [simDropId, setSimDropId] = useState("");
  const [simProgress, setSimProgress] = useState("1");
  const [simBusy, setSimBusy] = useState(false);
  const [levels, setLevels] = useState<LevelFilter>(ALL_LEVELS);
  const [visibleCount, setVisibleCount] = useState(LOG_WINDOW_STEP);
  const deferredQuery = useDeferredValue(query);
  const listRef = useRef<HTMLDivElement | null>(null);
  const pendingRef = useRef<LogEntry[]>([]);
  const pausedLogRef = useRef<boolean | null>(null);
  const autoScrollLogRef = useRef<boolean | null>(null);

  useEffect(() => {
    if (pausedLogRef.current === null) {
      pausedLogRef.current = paused;
      return;
    }
    if (pausedLogRef.current === paused) return;
    pausedLogRef.current = paused;
    pushLog("info", ["debug: pause", { paused }]);
  }, [paused]);

  useEffect(() => {
    if (autoScrollLogRef.current === null) {
      autoScrollLogRef.current = autoScroll;
      return;
    }
    if (autoScrollLogRef.current === autoScroll) return;
    autoScrollLogRef.current = autoScroll;
    pushLog("info", ["debug: auto-scroll", { enabled: autoScroll }]);
  }, [autoScroll]);

  const flushPending = useCallback(() => {
    if (pendingRef.current.length === 0) return;
    const batch = pendingRef.current;
    pendingRef.current = [];
    setLogs((prev) => {
      const next = [...prev, ...batch];
      if (next.length > LOG_LIMIT) {
        next.splice(0, next.length - LOG_LIMIT);
      }
      return next;
    });
  }, []);

  useEffect(() => {
    if (paused) return;
    const unsubscribe = subscribeLogs((entry) => {
      pendingRef.current.push(entry);
    });
    return () => {
      flushPending();
      unsubscribe();
      pendingRef.current = [];
    };
  }, [paused, flushPending]);

  useInterval(flushPending, 250, !paused);

  useEffect(() => {
    if (!paused) {
      setLogs(getLogBuffer());
      return;
    }
    if (pendingRef.current.length === 0) return;
    const batch = pendingRef.current;
    pendingRef.current = [];
    setLogs((prev) => {
      const next = [...prev, ...batch];
      if (next.length > LOG_LIMIT) {
        next.splice(0, next.length - LOG_LIMIT);
      }
      return next;
    });
  }, [paused]);

  useEffect(() => {
    if (!autoScroll || paused) return;
    const node = listRef.current;
    if (node) {
      node.scrollTop = node.scrollHeight;
    }
  }, [logs, autoScroll, paused]);

  const snapshotText = useMemo(() => JSON.stringify(snapshot, null, 2), [snapshot]);
  const snapshotLines = useMemo(() => snapshotText.split("\n"), [snapshotText]);
  const counts = useMemo(() => {
    const byLevel: LevelCounts = { debug: 0, info: 0, warn: 0, error: 0 };
    for (const entry of logs) {
      byLevel[entry.level] += 1;
    }
    return byLevel;
  }, [logs]);

  const filtered = useMemo(() => {
    const needle = deferredQuery.trim().toLowerCase();
    return logs.filter((entry) => {
      if (!levels[entry.level]) return false;
      if (!needle) return true;
      return entry.messageLc.includes(needle) || entry.level.includes(needle);
    });
  }, [logs, levels, deferredQuery]);

  const highlightTerm = deferredQuery.trim();
  const effectiveVisibleCount = highlightTerm ? SEARCH_LOG_WINDOW : visibleCount;
  const hiddenCount = Math.max(0, filtered.length - effectiveVisibleCount);
  const visibleLogs = useMemo(
    () => filtered.slice(Math.max(0, filtered.length - effectiveVisibleCount)),
    [effectiveVisibleCount, filtered],
  );
  const structuredRows = useMemo(
    () =>
      groupStructuredRows(
        visibleLogs.map((entry) => structureLogEntry(entry, t("debug.emptyMessage"))),
      ),
    [t, visibleLogs],
  );

  const trackerStatus = snapshot.tracker;
  const trackerShards = useMemo(() => trackerStatus?.shards ?? [], [trackerStatus]);
  const trackerSummary = useMemo(() => summarizeTrackerShards(trackerShards), [trackerShards]);

  const suggestedDropId = snapshot.activeDropInfo?.id.trim() ?? "";

  useEffect(() => {
    if (!suggestedDropId) return;
    setSimDropId((prev) => (prev.trim().length ? prev : suggestedDropId));
  }, [suggestedDropId]);

  useEffect(() => {
    if (highlightTerm) {
      setVisibleCount(LOG_WINDOW_STEP);
    }
  }, [highlightTerm]);

  const numberFormatter = useMemo(
    () => new Intl.NumberFormat(language === "de" ? "de-DE" : "en-US"),
    [language],
  );
  const formatNumber = useCallback(
    (val: number) => numberFormatter.format(Math.max(0, val ?? 0)),
    [numberFormatter],
  );

  const relativeTimeFormatter = useMemo(
    () =>
      new Intl.RelativeTimeFormat(language === "de" ? "de-DE" : "en-US", {
        numeric: "auto",
      }),
    [language],
  );
  const formatRelativeTime = useCallback(
    (value: number | string | null | undefined) => {
      const timestamp = parseTimeValue(value);
      if (!timestamp) return t("debug.summary.noSignal");
      const diffMs = timestamp - Date.now();
      const absMs = Math.abs(diffMs);
      if (absMs < 60_000) {
        return relativeTimeFormatter.format(Math.round(diffMs / 1000), "second");
      }
      if (absMs < 3_600_000) {
        return relativeTimeFormatter.format(Math.round(diffMs / 60_000), "minute");
      }
      if (absMs < 86_400_000) {
        return relativeTimeFormatter.format(Math.round(diffMs / 3_600_000), "hour");
      }
      return relativeTimeFormatter.format(Math.round(diffMs / 86_400_000), "day");
    },
    [relativeTimeFormatter, t],
  );

  const inventoryStatusLabel = useCallback(
    (status: InventoryState["status"]) => {
      if (status === "loading") return t("inventory.loading");
      if (status === "error") return t("inventory.error");
      if (status === "idle") return t("inventory.idle");
      return t("session.ready");
    },
    [t],
  );

  const trackerConnectionLabel = useCallback(
    (state?: UserPubSubConnectionState) => t(`control.trackerConn.${state ?? "disconnected"}`),
    [t],
  );

  const watchAgeMs = snapshot.watch.lastOk ? Date.now() - snapshot.watch.lastOk : null;
  const topPerfEntry = snapshot.perf.items[0] ?? null;

  const statusCells = useMemo<DebugStatusCell[]>(
    () => [
      {
        key: "watching",
        label: t("debug.summary.watching"),
        value: snapshot.watching?.name.trim() || t("debug.summary.watchingIdle"),
        meta:
          snapshot.watching?.game.trim() ||
          snapshot.priority.activeTargetGame.trim() ||
          t("debug.runtime.none"),
        tone: (snapshot.watching ? "ok" : "idle") satisfies SummaryTone,
      },
      {
        key: "watch",
        label: t("debug.summary.watchPing"),
        value: formatRelativeTime(snapshot.watch.lastOk),
        meta: snapshot.watch.error?.message
          ? snapshot.watch.error.message
          : t("debug.summary.nextCheck", {
              time: formatRelativeTime(snapshot.watch.nextAt),
            }),
        tone: (snapshot.watch.error
          ? "error"
          : watchAgeMs === null
            ? "idle"
            : watchAgeMs > WATCH_INTERVAL_MS * 2
              ? "warn"
              : "ok") satisfies SummaryTone,
      },
      {
        key: "inventory",
        label: t("debug.summary.inventory"),
        value:
          snapshot.inventory.status === "ready"
            ? t("debug.summary.items", {
                count: formatNumber(snapshot.inventory.items),
              })
            : inventoryStatusLabel(snapshot.inventory.status),
        meta: snapshot.inventory.refreshing
          ? t("debug.runtime.refreshing")
          : t("debug.summary.lastSeen", {
              time: formatRelativeTime(snapshot.inventory.fetchedAt),
            }),
        tone: (snapshot.inventory.status === "error"
          ? "error"
          : snapshot.inventory.refreshing || snapshot.inventory.status === "loading"
            ? "warn"
            : snapshot.inventory.status === "ready"
              ? "ok"
              : "idle") satisfies SummaryTone,
      },
      {
        key: "tracker",
        label: t("debug.summary.tracker"),
        value:
          trackerSummary.total > 0
            ? t("debug.summary.shardsConnected", {
                connected: formatNumber(trackerSummary.connected),
                total: formatNumber(trackerSummary.total),
              })
            : trackerConnectionLabel(trackerStatus?.connectionState),
        meta: t("debug.summary.subscriptions", {
          active: formatNumber(trackerStatus?.subscriptions ?? 0),
          desired: formatNumber(trackerStatus?.desiredSubscriptions ?? 0),
        }),
        tone: (trackerStatus?.state === "error"
          ? "error"
          : trackerStatus?.connectionState === "connecting"
            ? "warn"
            : trackerStatus?.state === "ok"
              ? "ok"
              : "idle") satisfies SummaryTone,
      },
      {
        key: "pubsub",
        label: t("debug.summary.pubsub"),
        value: trackerConnectionLabel(snapshot.userPubSub?.connectionState),
        meta: snapshot.userPubSub?.listening
          ? t("debug.summary.events", {
              count: formatNumber(snapshot.userPubSub?.events ?? 0),
            })
          : t("debug.summary.notListening"),
        tone: (snapshot.userPubSub?.lastErrorMessage
          ? "error"
          : snapshot.userPubSub?.connectionState === "connecting"
            ? "warn"
            : snapshot.userPubSub?.connectionState === "connected"
              ? "ok"
              : "idle") satisfies SummaryTone,
      },
      {
        key: "render",
        label: t("debug.summary.render"),
        value: topPerfEntry ? `${formatNumber(Math.round(topPerfEntry.avgMs))} ms` : "—",
        meta: topPerfEntry
          ? t("debug.summary.topComponent", {
              id: topPerfEntry.id,
              time: formatNumber(Math.round(topPerfEntry.avgMs)),
            })
          : t("debug.summary.noSamples"),
        tone: (topPerfEntry ? "ok" : "idle") satisfies SummaryTone,
      },
    ],
    [
      formatNumber,
      formatRelativeTime,
      inventoryStatusLabel,
      snapshot.inventory.fetchedAt,
      snapshot.inventory.items,
      snapshot.inventory.refreshing,
      snapshot.inventory.status,
      snapshot.priority.activeTargetGame,
      snapshot.userPubSub?.connectionState,
      snapshot.userPubSub?.events,
      snapshot.userPubSub?.lastErrorMessage,
      snapshot.userPubSub?.listening,
      snapshot.watch.error,
      snapshot.watch.lastOk,
      snapshot.watch.nextAt,
      snapshot.watching,
      t,
      topPerfEntry,
      trackerConnectionLabel,
      trackerStatus?.connectionState,
      trackerStatus?.desiredSubscriptions,
      trackerStatus?.state,
      trackerStatus?.subscriptions,
      trackerSummary,
      watchAgeMs,
    ],
  );

  const runtimeFacts = useMemo<DebugFact[]>(
    () => [
      {
        key: "stream",
        label: t("debug.runtime.channel"),
        value: snapshot.watching?.name.trim() || t("debug.summary.watchingIdle"),
        meta: snapshot.watching?.game.trim() || snapshot.watching?.login?.trim() || "",
      },
      {
        key: "target",
        label: t("debug.runtime.target"),
        value:
          snapshot.priority.activeTargetGame.trim() ||
          snapshot.targetGame.trim() ||
          t("debug.runtime.none"),
        meta: t("debug.summary.channels", {
          count: formatNumber(snapshot.channels.count),
        }),
      },
      {
        key: "drop",
        label: t("debug.runtime.drop"),
        value: snapshot.activeDropInfo?.title.trim() || t("debug.runtime.none"),
        meta: snapshot.activeDropInfo
          ? `${formatNumber(snapshot.activeDropInfo.earnedMinutes)}/${formatNumber(
              snapshot.activeDropInfo.requiredMinutes,
            )} min`
          : "",
      },
      {
        key: "inventory",
        label: t("debug.runtime.inventoryRefresh"),
        value: snapshot.inventory.refreshing
          ? t("debug.runtime.refreshing")
          : formatRelativeTime(snapshot.inventoryRefresh.nextAt),
        meta: t("debug.summary.lastSeen", {
          time: formatRelativeTime(snapshot.inventoryRefresh.lastRun),
        }),
      },
      {
        key: "channels",
        label: t("debug.runtime.channelRefresh"),
        value: snapshot.channels.refreshing
          ? t("debug.runtime.refreshing")
          : t("debug.summary.channels", {
              count: formatNumber(snapshot.channels.count),
            }),
        meta: snapshot.channels.diff
          ? `+${formatNumber(snapshot.channels.diff.added)} / -${formatNumber(
              snapshot.channels.diff.removed,
            )} / ${formatNumber(snapshot.channels.diff.updated)} ${t("debug.runtime.updated")}`
          : snapshot.channels.error?.message || "",
      },
    ],
    [
      formatNumber,
      formatRelativeTime,
      snapshot.activeDropInfo,
      snapshot.channels.count,
      snapshot.channels.diff,
      snapshot.channels.error?.message,
      snapshot.channels.refreshing,
      snapshot.inventory.refreshing,
      snapshot.inventoryRefresh.lastRun,
      snapshot.inventoryRefresh.nextAt,
      snapshot.priority.activeTargetGame,
      snapshot.targetGame,
      snapshot.watching?.game,
      snapshot.watching?.login,
      snapshot.watching?.name,
      t,
    ],
  );

  const togglePaused = () => {
    setPaused((prev) => !prev);
  };

  const toggleAutoScroll = () => {
    setAutoScroll((prev) => !prev);
  };

  const copySnapshot = async () => {
    try {
      await navigator.clipboard.writeText(snapshotText);
      setCopied(true);
      pushLog("info", ["debug: snapshot copied"]);
      window.setTimeout(() => setCopied(false), 1400);
    } catch (err) {
      pushLog("warn", ["debug: snapshot copy failed", err]);
    }
  };

  const copyReport = async () => {
    try {
      const report = buildDebugReport({
        appVersion: snapshot.appVersion,
        now: Date.now(),
        snapshotText: JSON.stringify(redactSnapshotForReport(snapshot), null, 2),
        // The whole buffer: the shown list stops updating while paused.
        logs: getLogBuffer(),
      });
      await navigator.clipboard.writeText(report);
      setReportCopied(true);
      pushLog("info", ["debug: report copied"]);
      window.setTimeout(() => setReportCopied(false), 1400);
    } catch (err) {
      pushLog("warn", ["debug: report copy failed", err]);
    }
  };

  const emitDebugEvent = async (kind: "drop-progress" | "drop-claim" | "notification") => {
    if (kind !== "notification" && simDropId.trim().length === 0) {
      pushLog("warn", ["debug: missing drop id for pubsub simulation"]);
      return;
    }
    const progressValue =
      Number.isFinite(Number(simProgress)) && Number(simProgress) >= 0
        ? Math.floor(Number(simProgress))
        : 0;
    setSimBusy(true);
    try {
      const payload =
        kind === "drop-progress"
          ? {
              kind,
              dropId: simDropId.trim(),
              currentProgressMin: progressValue,
              requiredProgressMin: Math.max(progressValue, 1),
            }
          : kind === "drop-claim"
            ? {
                kind,
                dropId: simDropId.trim(),
                dropInstanceId: `debug-claim-${Date.now()}`,
              }
            : {
                kind,
                notificationType: "user_drop_reward_reminder_notification",
              };
      const res = (await window.appApi.twitch.debugEmitUserPubSubEvent(payload)) as {
        ok?: boolean;
        message?: string;
      };
      if (!res?.ok) {
        throw new Error(res?.message || "unknown debug emit error");
      }
      pushLog("info", [t("debug.sim.sent"), payload]);
    } catch (err) {
      pushLog("warn", [t("debug.sim.failed"), err]);
    } finally {
      setSimBusy(false);
    }
  };

  return (
    <div className="@container flex flex-col gap-4">
      {/* Header */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="min-w-0">
          <h1 className="m-0 text-[22px] font-semibold text-[color:var(--dp-text)]">
            {t("debug.title")}
          </h1>
          <p className="m-0 mt-1 text-[13px] text-[color:var(--dp-text-dim)]">
            {t("debug.subtitle")}
          </p>
        </div>
        <Button type="button" variant="dp-outline" size="dp-md" onClick={copyReport}>
          <Copy size={14} strokeWidth={1.7} aria-hidden="true" />
          {reportCopied ? t("debug.copied") : t("debug.copyReport")}
        </Button>
      </div>

      <DebugStatusStrip cells={statusCells} />

      {/* Investigation: runtime + log */}
      <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,2fr)] items-start gap-4">
        <DebugRuntimePanel
          facts={runtimeFacts}
          trackerShards={trackerShards}
          formatNumber={formatNumber}
        />
        <DebugLogPanel
          paused={paused}
          autoScroll={autoScroll}
          query={query}
          setQuery={setQuery}
          levels={levels}
          setLevels={setLevels}
          counts={counts}
          visibleCount={visibleCount}
          setVisibleCount={setVisibleCount}
          hiddenCount={hiddenCount}
          visibleLogsLength={visibleLogs.length}
          filteredLength={filtered.length}
          highlightTerm={highlightTerm}
          structuredRows={structuredRows}
          listRef={listRef}
          totalLogs={logs.length}
          onClear={() => {
            clearLogBuffer();
            resetPerfStore();
            setLogs([]);
          }}
          onResetFilter={() => {
            setLevels(ALL_LEVELS);
            setQuery("");
          }}
          onTogglePaused={togglePaused}
          onToggleAutoScroll={toggleAutoScroll}
          formatNumber={formatNumber}
          logWindowStep={LOG_WINDOW_STEP}
        />
      </div>

      {/* Advanced */}
      <DebugAdvancedPanel
        simDropId={simDropId}
        setSimDropId={setSimDropId}
        simProgress={simProgress}
        setSimProgress={setSimProgress}
        simBusy={simBusy}
        onEmit={emitDebugEvent}
        copied={copied}
        onCopy={copySnapshot}
        snapshotLines={snapshotLines}
      />
    </div>
  );
}
