import type { StatsState } from "@renderer/shared/types";
import { useI18n } from "@renderer/shared/i18n";
import { Button } from "@renderer/shared/components/ui/button";
import { EmptyState } from "@renderer/shared/components/EmptyState";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import { StatsHeader } from "./StatsHeader";
import { KpiCards, KpiCardsSkeleton } from "./KpiCards";
import { WatchTimeTrend, WatchTimeTrendSkeleton } from "./WatchTimeTrend";
import { TopGamesPanel } from "./TopGamesPanel";
import { ActivityHeatmap } from "./ActivityHeatmap";
import { ActivityPanel } from "@renderer/features/overview/ActivityPanel";
import { MAX_ACTIVITY } from "@renderer/shared/utils/activityFeed";
import { computeStreaks, hasNoWatchTime } from "./statsDerive";

export type StatsViewProps = {
  stats: StatsState;
  onRetry: () => void;
};

const PAGE = "mx-auto flex w-full max-w-[1280px] flex-col gap-5";

/** The page's real structure with placeholders, so nothing jumps when the stats arrive. */
function StatsSkeleton() {
  const { t } = useI18n();
  return (
    <div aria-busy="true" className={PAGE}>
      <span role="status" className="sr-only">
        {t("stats.loading")}
      </span>
      <div>
        <h1 className="m-0 text-[22px] font-semibold text-[color:var(--dp-text)]">
          {t("stats.title")}
        </h1>
        <div className="mt-1 flex h-[16.5px] items-center">
          <Skeleton className="h-[11px] w-[180px]" />
        </div>
      </div>
      <KpiCardsSkeleton />
      <div className="grid grid-cols-1 items-start gap-5 lg:grid-cols-[minmax(0,2fr)_minmax(300px,1fr)]">
        <WatchTimeTrendSkeleton />
      </div>
    </div>
  );
}

export function StatsView({ stats, onRetry }: StatsViewProps) {
  const { t } = useI18n();

  if (stats.status === "idle" || stats.status === "loading") return <StatsSkeleton />;

  if (stats.status === "error") {
    return (
      <div className={PAGE}>
        <h1 className="m-0 text-[22px] font-semibold text-[color:var(--dp-text)]">
          {t("stats.title")}
        </h1>
        <EmptyState
          text={t("stats.error")}
          hint={resolveErrorMessage(t, { code: stats.code, message: stats.message })}
          mono
          action={
            <Button variant="dp-outline" size="dp-md" onClick={onRetry}>
              {t("common.tryAgain")}
            </Button>
          }
        />
      </div>
    );
  }

  const { data } = stats;
  const { current, longest } = computeStreaks(data.daily);
  const gamesCount = Object.keys(data.claimsByGame).length;

  return (
    <div className={PAGE}>
      <StatsHeader lastReset={data.lastReset} />

      <KpiCards
        totalMinutes={data.totalMinutes}
        totalClaims={data.totalClaims}
        gamesCount={gamesCount}
        currentStreak={current}
        bestStreak={longest}
      />

      <div className="grid grid-cols-1 items-start gap-5 lg:grid-cols-[minmax(0,2fr)_minmax(300px,1fr)]">
        <WatchTimeTrend daily={data.daily} empty={hasNoWatchTime(data)} />
        <TopGamesPanel claimsByGame={data.claimsByGame} />
        <ActivityHeatmap daily={data.daily} />
        <ActivityPanel maxItems={MAX_ACTIVITY} />
      </div>
    </div>
  );
}
