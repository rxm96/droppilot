import * as React from "react";
import type {
  CampaignSummary,
  FilterKey,
  InventoryItem,
  InventoryState,
} from "@renderer/shared/types";
import type { FarmPlan } from "@renderer/shared/domain/farmPlan";
import type {
  InventoryPhase,
  TwitchNotice as TwitchNoticeState,
} from "@renderer/shared/domain/loadState";
import { EmptyState } from "@renderer/shared/components/EmptyState";
import { TwitchNotice } from "@renderer/shared/components/TwitchNotice";
import { Button } from "@renderer/shared/components/ui/button";
import { ChevronDown } from "@renderer/shared/lib/icons";
import { cn } from "@renderer/shared/lib/utils";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import { useI18n } from "@renderer/shared/i18n";
import { buildDropsView, resolveDropsEmpty, type DropsEmpty, type DropsGroup } from "./dropsModel";
import { useInventoryViewState } from "./useInventoryViewState";
import { DropsHeader } from "./DropsHeader";
import { DropsFilter } from "./DropsFilter";
import { DropGroup, type DropGroupProps } from "./DropGroup";
import { DropGroupSkeleton } from "./DropGroupSkeleton";
import { useProgressiveGroups } from "./progressiveGroups";

type InventoryProps = {
  inventory: InventoryState;
  filter: FilterKey;
  onFilterChange: (key: FilterKey) => void;
  refreshing: boolean;
  onRefresh: () => void;
  campaigns: CampaignSummary[];
  /** Where the drops data stands (resolveInventoryPhase). */
  phase: InventoryPhase;
  /** The last drop check failed (resolveTwitchNotice); null when it did not. */
  twitchNotice: TwitchNoticeState | null;
  signingIn: boolean;
  onSignIn: () => void;
  /** The overview's farm plan: ready times and farm order. */
  farmPlan: FarmPlan;
  /** The user's ranked games (resolvePriorityGameNames). */
  rankedGames: string[];
  /** The watched drop with its live minutes; null while paused or idle. */
  activeDrop: { id: string; earnedMinutes: number } | null;
  watchingChannel: string | null;
  /** The rule "Wait": only the user's games are farmed. */
  obeyPriority: boolean;
  allowUnlinkedGames: boolean;
  autoClaim: boolean;
  onAddPriorityGame: (game: string) => void;
  onOpenAccountLink: (url?: string) => void;
};

type GroupListProps = Omit<DropGroupProps, "group"> & { groups: DropsGroup[] };

type DropsEmptyStateProps = {
  kind: Exclude<DropsEmpty, "loading">;
  notice: TwitchNoticeState | null;
  refreshing: boolean;
  signingIn: boolean;
  onRefresh: () => void;
  onShowAll: () => void;
  onSignIn: () => void;
};

/** The empty list, by reason, with at most one button. */
function DropsEmptyState({
  kind,
  notice,
  refreshing,
  signingIn,
  onRefresh,
  onShowAll,
  onSignIn,
}: DropsEmptyStateProps) {
  const { t } = useI18n();
  switch (kind) {
    case "signed-out":
      return (
        <EmptyState
          text={t("drops.empty.signedOut")}
          action={
            <Button variant="dp-primary" size="dp-md" onClick={onSignIn} disabled={signingIn}>
              {signingIn ? t("session.login") : t("overview.hero.signIn")}
            </Button>
          }
        />
      );
    case "failed":
      return (
        <EmptyState
          text={t("twitch.failed")}
          hint={notice ? resolveErrorMessage(t, notice.error) : undefined}
          mono
          action={
            <Button variant="dp-outline" size="dp-md" onClick={onRefresh} disabled={refreshing}>
              {refreshing ? t("drops.refreshing") : t("common.tryAgain")}
            </Button>
          }
        />
      );
    case "no-match":
      return (
        <EmptyState
          text={t("drops.empty.noMatch")}
          action={
            <Button variant="dp-outline" size="dp-md" onClick={onShowAll}>
              {t("drops.empty.showAll")}
            </Button>
          }
        />
      );
    case "none":
      return (
        <EmptyState
          text={t("drops.empty.none")}
          hint={t("drops.empty.noneHint")}
          action={
            <Button variant="dp-outline" size="dp-md" onClick={onRefresh} disabled={refreshing}>
              {refreshing ? t("drops.refreshing") : t("drops.empty.checkNow")}
            </Button>
          }
        />
      );
  }
}

function GroupList({ groups, ...groupProps }: GroupListProps) {
  return useProgressiveGroups(groups).map((group) => (
    <DropGroup key={group.game} group={group} {...groupProps} />
  ));
}

/** The drops view: every drop, grouped by game in farm order. */
export function InventoryView({
  inventory,
  filter,
  onFilterChange,
  refreshing,
  onRefresh,
  campaigns,
  phase,
  twitchNotice: notice,
  signingIn,
  onSignIn,
  farmPlan,
  rankedGames,
  activeDrop,
  watchingChannel,
  obeyPriority,
  allowUnlinkedGames,
  autoClaim,
  onAddPriorityGame,
  onOpenAccountLink,
}: InventoryProps) {
  const { t } = useI18n();
  const state = useInventoryViewState();

  const allItems: InventoryItem[] = React.useMemo(() => {
    if (inventory.status === "ready") return inventory.items;
    if (inventory.status === "error" && inventory.items) return inventory.items;
    return [];
  }, [inventory]);

  const view = React.useMemo(
    () =>
      buildDropsView({
        items: allItems,
        campaigns,
        plan: farmPlan,
        rankedGames,
        activeDrop,
        watchingChannel,
        filter,
        search: state.search,
        now: Date.now(),
      }),
    [activeDrop, allItems, campaigns, farmPlan, filter, rankedGames, state.search, watchingChannel],
  );

  const isLoading = phase === "loading";
  const empty =
    view.groups.length === 0
      ? resolveDropsEmpty({
          phase,
          itemCount: allItems.length,
          filter,
          search: state.search,
        })
      : null;
  const { setSearch } = state;
  const showAll = React.useCallback(() => {
    onFilterChange("all");
    setSearch("");
  }, [onFilterChange, setSearch]);

  // From the plan, not the filtered view: a search can hide the watching row.
  const farmingGame =
    farmPlan.rows.find((r) => r.kind === "drop" && r.status === "watching")?.game ?? null;

  const rules = React.useMemo(
    () => ({ obeyPriority, allowUnlinkedGames, autoClaim }),
    [allowUnlinkedGames, autoClaim, obeyPriority],
  );

  const groupProps = {
    openDropId: state.openDropId,
    onToggleDrop: state.toggleDrop,
    campaigns,
    rankedGames,
    farmingGame,
    rules,
    onAddPriorityGame,
    onOpenAccountLink,
  };

  return (
    <div className="mx-auto flex max-w-[1280px] flex-col gap-[18px]">
      <DropsHeader
        loading={isLoading}
        totalDrops={view.totalDrops}
        totalGames={view.totalGames}
        search={state.search}
        onSearchChange={state.setSearch}
        refreshing={refreshing}
        refreshDisabled={refreshing || isLoading}
        onRefresh={onRefresh}
      />

      {/* At the top, not under a long list: the drops below are not fresh. */}
      {notice?.kind === "stale" && (
        <TwitchNotice notice={notice} onRetry={onRefresh} retrying={refreshing} />
      )}

      <DropsFilter
        filter={filter}
        counts={view.counts}
        loading={isLoading}
        onFilterChange={onFilterChange}
      />

      {empty === "loading" ? (
        <div aria-busy="true" className="flex flex-col gap-[18px]">
          <span role="status" className="sr-only">
            {t("drops.empty.loading")}
          </span>
          <DropGroupSkeleton rows={3} />
          <DropGroupSkeleton rows={2} />
        </div>
      ) : empty ? (
        <DropsEmptyState
          kind={empty}
          notice={notice}
          refreshing={refreshing}
          signingIn={signingIn}
          onRefresh={onRefresh}
          onShowAll={showAll}
          onSignIn={onSignIn}
        />
      ) : (
        // A new filter starts over with the first screen.
        <GroupList key={filter} groups={view.groups} actions {...groupProps} />
      )}

      {view.expired.length > 0 && (
        <section className="flex flex-col gap-3">
          <button
            type="button"
            aria-expanded={state.expiredOpen}
            onClick={state.toggleExpired}
            className="inline-flex items-center gap-2 self-start font-mono text-[12px] text-[color:var(--dp-text-dimmer)] hover:text-[color:var(--dp-text)]"
          >
            <ChevronDown
              size={12}
              strokeWidth={1.8}
              className={cn("transition-transform", !state.expiredOpen && "-rotate-90")}
            />
            {t("drops.expired.toggle", { count: view.expiredCount })}
          </button>
          {state.expiredOpen && <GroupList groups={view.expired} actions={false} {...groupProps} />}
        </section>
      )}
    </div>
  );
}
