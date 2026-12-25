import * as React from "react";
import { GameTile } from "@renderer/shared/components/GameTile";
import { Button } from "@renderer/shared/components/ui/button";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { useI18n } from "@renderer/shared/i18n";
import { FarmingPill, GameMetaLine } from "./GameMetaLine";
import type { FallbackRule, OtherGame, OthersEmptyReason } from "./gamesModel";

const EMPTY_TEXT = {
  "signed-out": "games.others.empty.signedOut",
  failed: "games.others.empty.failed",
  "no-drops": "games.others.empty.noDrops",
  "all-listed": "games.others.empty",
} as const satisfies Record<OthersEmptyReason, string>;

export type OtherGamesPanelProps = {
  others: OtherGame[];
  rule: FallbackRule;
  /** The drops are still loading: placeholder rows, not "every game is in your list". */
  loading: boolean;
  /** Why `others` is empty (resolveOthersEmptyReason). */
  emptyReason: OthersEmptyReason;
  /** Loads the drops again after a failed fetch. */
  onRetry: () => void;
  retrying: boolean;
  onAdd: (game: string) => void;
};

/** Games with drops that are not in the user's list, each with "+ add". */
export function OtherGamesPanel({
  others,
  rule,
  loading,
  emptyReason,
  onRetry,
  retrying,
  onAdd,
}: OtherGamesPanelProps) {
  const { t } = useI18n();
  const headingId = React.useId();
  return (
    <section
      aria-labelledby={headingId}
      aria-busy={loading || undefined}
      className="overflow-hidden rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)]"
    >
      <div className="border-b border-[color:var(--dp-border)] px-[18px] py-3.5">
        <h2
          id={headingId}
          className="m-0 font-mono text-[11px] font-normal text-[color:var(--dp-text-dimmer)]"
        >
          {t(rule === "wait" ? "games.others.title.wait" : "games.others.title.farmOthers")}
        </h2>
      </div>
      {loading ? (
        <ul className="m-0 list-none p-0">
          {[120, 96, 140].map((width) => (
            <li
              key={width}
              className="flex items-center gap-3 border-t border-[color:var(--dp-border)] px-[18px] py-3 first:border-t-0"
            >
              <Skeleton className="h-[30px] w-[30px] flex-none rounded-[var(--dp-radius-sm)]" />
              <div className="min-w-0 flex-1">
                <div className="flex h-[21px] items-center">
                  <Skeleton className="h-3" style={{ width }} />
                </div>
                <div className="flex h-[16.5px] items-center">
                  <Skeleton className="h-[9px] w-[90px]" />
                </div>
              </div>
            </li>
          ))}
        </ul>
      ) : others.length === 0 ? (
        <div className="flex flex-col items-start gap-3 p-[18px]">
          <p className="m-0 text-[13px] text-[color:var(--dp-text-dim)]">
            {t(EMPTY_TEXT[emptyReason])}
          </p>
          {emptyReason === "failed" && (
            <Button variant="dp-outline" size="dp-sm" onClick={onRetry} disabled={retrying}>
              {retrying ? t("drops.refreshing") : t("common.tryAgain")}
            </Button>
          )}
        </div>
      ) : (
        <ul className="m-0 list-none p-0">
          {others.map((game) => (
            <li
              key={game.game}
              className="flex items-center gap-3 border-t border-[color:var(--dp-border)] px-[18px] py-3 first:border-t-0"
            >
              <GameTile url={game.imageUrl} code={game.code} size={30} faded={!game.farming} />
              <div className="min-w-0 flex-1">
                <div className="flex min-w-0 flex-wrap items-center gap-2 font-medium text-[color:var(--dp-text-dim)]">
                  <span className="truncate">{game.game}</span>
                  {game.farming && <FarmingPill />}
                </div>
                <GameMetaLine meta={game.meta} variant="count" />
              </div>
              <Button
                variant="dp-outline"
                size="dp-sm"
                onClick={() => onAdd(game.game)}
                aria-label={t("games.add.gameAria", { game: game.game })}
              >
                {t("games.add.button")}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
