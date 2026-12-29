import { cn } from "@renderer/shared/lib/utils";
import { useI18n } from "@renderer/shared/i18n";
import { DropStatusPill } from "@renderer/shared/components/DropStatusPill";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { formatBlockingReason } from "./engineVoice";
import { PlanClockText } from "./PlanClockText";
import type { PlanClock, PlanTable, PlanTableDropRow } from "./planTable";
import { formatMinutesLeft } from "@renderer/features/inventory/dropDetails";

export type PlanPanelProps = {
  table: PlanTable;
  /** The first drops are still loading: placeholder rows, never "nothing to plan". */
  loading: boolean;
  /** Logged out: there is no plan until the user signs in. */
  signedOut: boolean;
  onOpenGames: () => void;
};

const SKELETON_ROWS = ["58%", "44%", "52%"];

/** Placeholder rows with the real rows' padding and line heights. */
function SkeletonRows() {
  return (
    <>
      {SKELETON_ROWS.map((width) => (
        <tr key={width} className="border-t border-[color:var(--dp-border)] first:border-t-0">
          <td className="px-[22px] py-3">
            <Skeleton className="h-[11px] w-[38px]" />
          </td>
          <td className="py-3 pr-3">
            <div className="flex h-[19.5px] items-center">
              <Skeleton className="h-3 max-w-full" style={{ width }} />
            </div>
            <div className="flex h-[16.5px] items-center">
              <Skeleton className="h-[9px] w-16" />
            </div>
          </td>
          <td className="py-3">
            <Skeleton className="h-[11px] w-[60px]" />
          </td>
          <td className="px-[22px] py-3 text-right">
            <Skeleton className="h-[18px] w-[54px]" />
          </td>
        </tr>
      ))}
    </>
  );
}

/** A plan time: the clock, or "in 40m" while nothing is being earned. */
function PlanWhen({
  clock,
  minutes,
  durations,
}: {
  clock: PlanClock;
  minutes: number;
  durations: boolean;
}) {
  const { t } = useI18n();
  return durations ? (
    <>{t("overview.plan.in", { time: formatMinutesLeft(minutes) })}</>
  ) : (
    <PlanClockText value={clock} />
  );
}

function DropRow({ row, durations }: { row: PlanTableDropRow; durations: boolean }) {
  const { t } = useI18n();
  const active = row.status === "watching";
  const blocked = row.ready === null;
  const note =
    row.note?.kind === "ends-first"
      ? t("overview.plan.note.endsFirst")
      : row.note?.kind === "ends-soon"
        ? t("overview.plan.note.endsSoon", { time: row.note.endsIn })
        : row.note?.kind === "blocked"
          ? formatBlockingReason(row.note.reason, t)
          : null;
  return (
    <tr
      className={cn(
        "border-t border-[color:var(--dp-border)] first:border-t-0",
        active && "bg-[color:var(--dp-accent-soft)] shadow-[inset_2px_0_0_var(--dp-accent)]",
      )}
    >
      <td
        className={cn(
          "px-[22px] py-3 font-mono tabular-nums",
          active
            ? "text-[color:var(--dp-text)]"
            : blocked
              ? "text-[color:var(--dp-text-dimmer)]"
              : "text-[color:var(--dp-text-dim)]",
        )}
      >
        {row.ready ? (
          <>
            {row.earliest && (
              <span className="text-[color:var(--dp-text-dimmer)]">
                {t("overview.plan.earliest")}{" "}
              </span>
            )}
            <PlanWhen clock={row.ready} minutes={row.readyIn ?? 0} durations={durations} />
          </>
        ) : (
          "—"
        )}
      </td>
      <td className="py-3 pr-3">
        <div
          className={cn(
            "font-medium",
            blocked ? "text-[color:var(--dp-text-dim)]" : "text-[color:var(--dp-text)]",
          )}
        >
          {row.title}
        </div>
        <div className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          {row.game}
          {note && (
            <span
              className={
                row.note?.kind === "ends-first" ? "text-[color:var(--dp-signal-warn)]" : undefined
              }
            >
              {" · "}
              {note}
            </span>
          )}
        </div>
      </td>
      <td
        className={cn(
          "whitespace-nowrap py-3 font-mono tabular-nums",
          blocked ? "text-[color:var(--dp-text-dimmer)]" : "text-[color:var(--dp-text-dim)]",
        )}
      >
        {row.watched} / {row.required}
      </td>
      <td className="px-[22px] py-3 text-right">
        <DropStatusPill status={row.status} />
      </td>
    </tr>
  );
}

/** "plan · today": when each drop will be ready, in farm order. */
export function PlanPanel({ table, loading, signedOut, onOpenGames }: PlanPanelProps) {
  const { t } = useI18n();
  // The clock sits inside the sentence ("all done by 08:47 at the earliest").
  const [doneByBefore, doneByAfter = ""] = t("overview.plan.doneBy").split("{time}");
  return (
    <section
      aria-labelledby="plan-title"
      aria-busy={loading || undefined}
      className="overflow-hidden rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)]"
    >
      <div className="flex items-center justify-between gap-3 border-b border-[color:var(--dp-border)] px-[22px] py-4 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
        <h2 id="plan-title" className="m-0 text-[11px] font-normal">
          {t("overview.plan.header")}
        </h2>
        <span>
          {!loading && table.doneAt && (
            <>
              {doneByBefore}
              <span className="text-[color:var(--dp-text)]">
                <PlanClockText value={table.doneAt} />
              </span>
              {doneByAfter}
              {" · "}
            </>
          )}
          <button
            type="button"
            onClick={onOpenGames}
            className="text-[color:var(--dp-accent)] hover:text-[color:var(--dp-text)]"
          >
            {t("overview.plan.reorder")}
          </button>
        </span>
      </div>
      {!loading && table.rows.length === 0 ? (
        <div className="px-[22px] py-8 text-center text-[13px] text-[color:var(--dp-text-dim)]">
          {t(signedOut ? "overview.plan.signedOut" : "overview.plan.empty")}
        </div>
      ) : (
        <table className="w-full border-collapse text-[13px]">
          <thead>
            <tr className="text-left font-mono text-[10px] text-[color:var(--dp-text-dimmer)]">
              <th className="px-[22px] py-2.5 font-normal">{t("overview.plan.col.ready")}</th>
              <th className="py-2.5 font-normal">{t("overview.plan.col.drop")}</th>
              <th className="py-2.5 font-normal">{t("overview.plan.col.watched")}</th>
              <th className="px-[22px] py-2.5 text-right font-normal">
                {t("overview.plan.col.status")}
              </th>
            </tr>
          </thead>
          <tbody className="border-t border-[color:var(--dp-border)]">
            {loading ? (
              <SkeletonRows />
            ) : (
              table.rows.map((row) =>
                row.kind === "switch" ? (
                  <tr key={row.key} className="border-t border-[color:var(--dp-border)]">
                    <td
                      colSpan={4}
                      className="bg-[color:var(--dp-bg-app)] px-[22px] py-2 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]"
                    >
                      {t(
                        row.ranked ? "overview.plan.switchRanked" : "overview.plan.switchUnranked",
                        {
                          game: row.game,
                        },
                      )}
                      {" · "}
                      {t("overview.plan.earliest")}{" "}
                      <PlanWhen clock={row.at} minutes={row.atIn} durations={table.durations} />
                    </td>
                  </tr>
                ) : (
                  <DropRow key={row.key} row={row} durations={table.durations} />
                ),
              )
            )}
          </tbody>
        </table>
      )}
      {!loading && table.hiddenCount > 0 && (
        <div className="border-t border-[color:var(--dp-border)] px-[22px] py-2.5 text-center font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          {t("overview.plan.more", { count: table.hiddenCount })}
        </div>
      )}
    </section>
  );
}
