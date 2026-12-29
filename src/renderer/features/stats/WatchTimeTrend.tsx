import * as React from "react";
import { useI18n } from "@renderer/shared/i18n";
import { cn } from "@renderer/shared/lib/utils";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { buildWatchChart, formatHoursShort, formatWatchTime } from "./statsDerive";

export type WatchTimeTrendProps = {
  daily: Record<string, { minutes: number; claims: number }>;
  /** Nothing watched yet: a sentence in place of the flat chart. */
  empty?: boolean;
};

type Range = 7 | 30 | 90;
const RANGES: Range[] = [7, 30, 90];
const CHART_HEIGHT = 180;

/** Watch time per day as bars, with a 7d / 30d / 90d range, summary and y-axis ticks. */
export function WatchTimeTrend({ daily, empty }: WatchTimeTrendProps) {
  const { t, language } = useI18n();
  const [range, setRange] = React.useState<Range>(30);
  const headingId = React.useId();
  // Local midnight: day resolution is enough and keeps the memo stable within a day.
  const today = new Date().setHours(0, 0, 0, 0);
  const chart = React.useMemo(() => buildWatchChart(daily, range, today), [daily, range, today]);

  const total = formatHoursShort(chart.totalMinutes, language);
  const fmtDate = (key: string) => {
    const [y, m, d] = key.split("-").map(Number);
    return new Date(y, m - 1, d).toLocaleDateString(language, {
      weekday: "short",
      day: "numeric",
      month: "short",
    });
  };

  return (
    <section
      aria-labelledby={headingId}
      className="flex min-w-0 flex-col gap-3.5 rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-[18px]"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2
            id={headingId}
            className="m-0 font-mono text-[11px] font-normal text-[color:var(--dp-text-dimmer)]"
          >
            {t("stats.trend.title")}
          </h2>
          <div className="mt-1 font-mono text-[12px] tabular-nums text-[color:var(--dp-text-dim)]">
            {t("stats.trend.summary", {
              total,
              days: range,
              avg: formatHoursShort(chart.avgMinutes, language),
            })}
          </div>
        </div>
        <div
          role="group"
          aria-label={t("stats.trend.rangeAria")}
          className="flex gap-0.5 rounded-[var(--dp-radius-md)] border border-[color:var(--dp-border)] p-[3px]"
        >
          {RANGES.map((r) => {
            const active = r === range;
            return (
              <button
                key={r}
                type="button"
                aria-pressed={active}
                onClick={() => setRange(r)}
                className={cn(
                  "min-h-[28px] rounded-[var(--dp-radius-xs)] px-2.5 font-mono text-[11px] transition-colors",
                  active
                    ? "bg-[color:var(--dp-bg-elevated-2)] text-[color:var(--dp-text)]"
                    : "text-[color:var(--dp-text-dimmer)] hover:text-[color:var(--dp-text)]",
                )}
              >
                {t(`stats.range.${r}`)}
              </button>
            );
          })}
        </div>
      </div>

      {empty ? (
        <div
          className="flex flex-col items-center justify-center gap-1 border-b border-[color:var(--dp-border)] px-4 text-center"
          style={{ height: CHART_HEIGHT }}
        >
          <p className="m-0 text-[14px] text-[color:var(--dp-text)]">{t("stats.empty.title")}</p>
          <p className="m-0 max-w-[46ch] text-[13px] leading-snug text-[color:var(--dp-text-dim)]">
            {t("stats.empty.hint")}
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-[34px_minmax(0,1fr)] gap-2">
          <div
            aria-hidden="true"
            className="flex flex-col justify-between text-right font-mono text-[10px] tabular-nums text-[color:var(--dp-text-dimmer)]"
            style={{ height: CHART_HEIGHT }}
          >
            {chart.ticks.map((tick, i) => (
              <span key={i} className="leading-none">
                {formatHoursShort(tick, language)}
              </span>
            ))}
          </div>
          <div
            role="img"
            aria-label={t("stats.trend.aria", { days: range, total })}
            className={cn(
              "flex items-end border-b border-[color:var(--dp-border)]",
              range > 30 ? "gap-px" : "gap-[3px]",
            )}
            style={{
              height: CHART_HEIGHT,
              // Grid lines at the top and halfway.
              background:
                "linear-gradient(var(--dp-border-soft), var(--dp-border-soft)) 0 0 / 100% 1px no-repeat, linear-gradient(var(--dp-border-soft), var(--dp-border-soft)) 0 50% / 100% 1px no-repeat",
            }}
          >
            {chart.bars.map((bar) => (
              <div
                key={bar.date}
                title={`${fmtDate(bar.date)} · ${formatWatchTime(bar.minutes)}`}
                className="min-w-0 flex-1 rounded-t-[2px]"
                style={{
                  height: `${bar.pct}%`,
                  background: bar.today
                    ? "var(--dp-accent)"
                    : "color-mix(in srgb, var(--dp-accent) 55%, transparent)",
                }}
              />
            ))}
          </div>
        </div>
      )}
      <div className="flex justify-between pl-[42px] font-mono text-[10px] text-[color:var(--dp-text-dimmer)]">
        <span>{t("stats.trend.daysAgo", { days: range - 1 })}</span>
        <span>{t("stats.trend.today")}</span>
      </div>
    </section>
  );
}

/** The chart frame with a placeholder, same height as the real chart. */
export function WatchTimeTrendSkeleton() {
  const { t } = useI18n();
  return (
    <section
      aria-hidden="true"
      className="flex min-w-0 flex-col gap-3.5 rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-[18px]"
    >
      <div className="flex min-h-[36px] flex-col justify-between">
        <div className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          {t("stats.trend.title")}
        </div>
        <Skeleton className="h-3 w-[180px]" />
      </div>
      <div className="pl-[42px]">
        <Skeleton className="block w-full" style={{ height: CHART_HEIGHT }} />
      </div>
      <div className="h-[15px]" />
    </section>
  );
}
