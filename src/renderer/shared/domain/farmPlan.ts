/**
 * buildFarmPlan — predicts when each drop will be ready, in the order the
 * watch engine will farm them. Feeds the overview's "plan · today" table.
 *
 * Time model: Twitch credits the open drops of the watched campaign at once
 * (tagged "together"). Other campaigns of the same game are assumed to run in
 * parallel too, so inside one game each drop is ready `required − earned`
 * minutes after that game starts at the earliest (the active drop uses its
 * live ETA instead). A drop chained behind prerequisites starts when its last
 * prerequisite is ready. The next game starts when the previous game's last
 * drop is ready, skipping a game the engine still holds then (stall cooldown
 * or stall-stop).
 *
 * Like the engine (compute_next_active_target_game), a game is left earlier
 * when a game the user ranked above it can be farmed again: between two
 * drops, never in the middle of one. The rest of the left game comes back at
 * its own rank, with the minutes it already got.
 *
 * The output is an estimate that assumes continuous watching. It reuses the
 * engine's own eligibility rules (canEarnDrop, sameGameName) so it lists the
 * same drops the engine would actually watch for.
 */
import type { InventoryItem } from "@renderer/shared/types";
import { canEarnDrop } from "@renderer/shared/domain/inventory";
import { sameGameName } from "@renderer/shared/domain/gameName";

/**
 * together: progresses at the same time as the watched drop (same campaign)
 * next: the first drop of the game that follows the watched one
 */
export type FarmPlanStatus = "watching" | "together" | "next" | "queued" | "blocked";
export type FarmPlanDropRow = {
  kind: "drop";
  dropId: string;
  game: string;
  title: string;
  campaignId?: string;
  earnedMinutes: number;
  requiredMinutes: number;
  /** Null when blocked. */
  readyAt: number | null;
  status: FarmPlanStatus;
  /** First entry of blockingReasonHints, or "blocked". Only on blocked rows. */
  blockedReason?: string;
  /** readyAt is after the campaign's endsAt. */
  wontFinishInTime: boolean;
};
export type FarmPlanSwitchRow = { kind: "switch"; game: string; at: number };
export type FarmPlanRow = FarmPlanDropRow | FarmPlanSwitchRow;
export type FarmPlan = { rows: FarmPlanRow[]; doneAt: number | null };
export type FarmPlanInput = {
  withCategories: Array<{ item: InventoryItem; category: string }>;
  /**
   * The user's own ranked games, resolved to inventory spelling
   * (resolvePriorityGameNames(priorityGames)). NOT computePriorityOrder: in
   * non-strict mode that also contains every unranked game, which would list
   * blocked rows for games the user never added. Only these games (and the
   * active target) get blocked rows.
   */
  gameOrder: string[];
  /** Output of computeFallbackOrder. */
  fallbackOrder: string[];
  obeyPriority: boolean;
  activeTargetGame: string;
  activeDrop: { id: string; eta: number | null } | null;
  allowUpcoming: boolean;
  now: number;
  /**
   * Games the engine will not pick until the given time: stall cooldowns, and
   * the stall-stopped game (Infinity).
   */
  holds?: Record<string, number>;
};

const MINUTE_MS = 60_000;
const PREREQ_PREFIX = "missing_prerequisite_drops:";

type Entry = { item: InventoryItem; category: string };

const hints = (item: InventoryItem): string[] =>
  (item.blockingReasonHints ?? []).filter((h): h is string => typeof h === "string");

const prerequisiteIds = (item: InventoryItem): string[] => {
  const hint = hints(item).find((h) => h.startsWith(PREREQ_PREFIX));
  return hint
    ? hint
        .slice(PREREQ_PREFIX.length)
        .split(",")
        .map((id) => id.trim())
        .filter(Boolean)
    : [];
};

// Mirrors main (service.ts): every hint except these two sets `blocked`.
const SOFT_HINTS = new Set(["missing_drop_instance_id", "account_not_linked"]);

/** Fully earned or waiting to be claimed: a "needs you"/claim concern, not a plan row. */
const isFinished = (item: InventoryItem): boolean =>
  item.isClaimable === true ||
  (Number(item.requiredMinutes) || 0) <= 0 ||
  (Number(item.earnedMinutes) || 0) >= (Number(item.requiredMinutes) || 0);

const endsAtMs = (item: InventoryItem): number =>
  item.endsAt ? Date.parse(item.endsAt) : Number.NaN;

const remainingMs = (item: InventoryItem): number =>
  Math.max(0, (Number(item.requiredMinutes) || 0) - (Number(item.earnedMinutes) || 0)) * MINUTE_MS;

function gameSequence(input: FarmPlanInput): { games: string[]; ranked: string[] } {
  const ranked: string[] = [];
  const games: string[] = [];
  const add = (list: string[], game: string) => {
    if (game.trim() && !list.some((g) => sameGameName(g, game))) list.push(game);
  };
  add(ranked, input.activeTargetGame);
  input.gameOrder.forEach((g) => add(ranked, g));
  ranked.forEach((g) => add(games, g));
  if (!input.obeyPriority) input.fallbackOrder.forEach((g) => add(games, g));
  return { games, ranked };
}

function dropRow(item: InventoryItem, readyAt: number | null): FarmPlanDropRow {
  const endsAt = endsAtMs(item);
  return {
    kind: "drop",
    dropId: item.id,
    game: item.game,
    title: item.title,
    campaignId: item.campaignId,
    earnedMinutes: Number(item.earnedMinutes) || 0,
    requiredMinutes: Number(item.requiredMinutes) || 0,
    readyAt,
    status: readyAt === null ? "blocked" : "queued",
    wontFinishInTime: readyAt !== null && Number.isFinite(endsAt) && readyAt > endsAt,
  };
}

export function buildFarmPlan(input: FarmPlanInput): FarmPlan {
  const { games, ranked } = gameSequence(input);
  const rows: FarmPlanRow[] = [];
  let cursor = input.now;
  let hadTimedGame = false;
  let doneAt: number | null = null;

  const holdUntil = (game: string): number =>
    Object.entries(input.holds ?? {}).find(([g]) => sameGameName(g, game))?.[1] ?? 0;
  const rank = (game: string): number => input.gameOrder.findIndex((g) => sameGameName(g, game));
  // The engine's is_ranked_above: on the user's list, and `other` is below it or not on it.
  const rankedAbove = (game: string, other: string): boolean =>
    rank(game) >= 0 && (rank(other) < 0 || rank(game) < rank(other));
  const canEarn = ({ item, category }: Entry) =>
    canEarnDrop(item, { category, allowUpcoming: input.allowUpcoming });
  // A game left early comes back later: the drops that already have a row,
  // and what the others still needed when the game was left.
  const listed = new Map<string, number | null>();
  const leftMs = new Map<string, number>();
  const left = (item: InventoryItem): number => leftMs.get(item.id) ?? remainingMs(item);
  const openEntries = (game: string): Entry[] =>
    input.withCategories.filter(
      ({ item }) =>
        sameGameName(item.game, game) &&
        !listed.has(item.id) &&
        item.status !== "claimed" &&
        !isFinished(item) &&
        !hints(item).includes("campaign_expired"),
    );

  const queue = [...games];
  while (queue.length > 0) {
    // Like the engine: a game still held at the cursor waits behind free ones.
    const free = queue.findIndex((g) => holdUntil(g) <= cursor);
    const [game] = queue.splice(Math.max(0, free), 1);
    const entries = openEntries(game);

    const readyAt = new Map<string, number>();
    const earnable = entries.filter(canEarn);
    // The inventory snapshot can be up to an hour old. The active drop's live
    // eta already includes the minutes watched since then; at best those
    // minutes also counted for every other drop of the same game.
    const activeEntry = earnable.find(({ item }) => item.id === input.activeDrop?.id);
    const liveEta = activeEntry ? (input.activeDrop?.eta ?? null) : null;
    const liveDeltaMs =
      activeEntry && liveEta !== null ? Math.max(0, cursor + left(activeEntry.item) - liveEta) : 0;
    for (const { item } of earnable) {
      readyAt.set(
        item.id,
        item.id === activeEntry?.item.id && liveEta !== null
          ? liveEta
          : cursor + Math.max(0, left(item) - liveDeltaMs),
      );
    }

    // Chained drops unlock during this session once their prerequisites are
    // ready; resolve them in passes so chains of any depth settle. Main sets
    // `blocked` because of the prerequisite hint, so recompute it without it.
    let pending = entries.filter((e) => {
      if (readyAt.has(e.item.id)) return false;
      if (prerequisiteIds(e.item).length === 0) return false;
      const rest = hints(e.item).filter((h) => !h.startsWith(PREREQ_PREFIX));
      const unchained = {
        ...e.item,
        blocked: rest.some((h) => !SOFT_HINTS.has(h)),
        blockingReasonHints: rest,
      };
      return canEarn({ item: unchained, category: e.category });
    });
    let progressed = true;
    while (pending.length > 0 && progressed) {
      progressed = false;
      pending = pending.filter(({ item }) => {
        // A prerequisite from an earlier visit of this game is ready by now.
        const prereqTimes = prerequisiteIds(item).map(
          (id) => readyAt.get(id) ?? (typeof listed.get(id) === "number" ? cursor : undefined),
        );
        if (prereqTimes.some((t) => t === undefined)) return true;
        readyAt.set(item.id, Math.max(...(prereqTimes as number[])) + left(item));
        progressed = true;
        return false;
      });
    }

    const isRanked = ranked.some((g) => sameGameName(g, game));
    const blocked = isRanked ? entries.filter(({ item }) => !readyAt.has(item.id)) : [];
    if (readyAt.size === 0 && blocked.length === 0) continue;

    const itemById = new Map(entries.map(({ item }) => [item.id, item]));
    // The engine credits the open (progress) drops of the watched drop's
    // campaign at once; without a campaign id only the drop itself. A drop
    // still chained behind a prerequisite is not credited yet.
    const campaignId = activeEntry?.item.campaignId;
    const together = (e: Entry): boolean =>
      Boolean(campaignId) &&
      e !== activeEntry &&
      e.item.campaignId === campaignId &&
      e.item.status === "progress" &&
      earnable.includes(e);
    const timed = entries
      .filter(({ item }) => readyAt.has(item.id))
      .map((e) => {
        const row = dropRow(e.item, readyAt.get(e.item.id) as number);
        if (together(e)) row.status = "together";
        return row;
      })
      .sort((a, b) => (a.readyAt as number) - (b.readyAt as number));
    // A drop whose campaign ends first stops counting at endsAt; the engine
    // moves on then, so the drop is over there rather than at its readyAt.
    const overAt = (row: FarmPlanDropRow): number =>
      row.wontFinishInTime
        ? endsAtMs(itemById.get(row.dropId) as InventoryItem)
        : (row.readyAt as number);

    // The first moment between two drops at which a game ranked above this
    // one is free and has something to earn: the engine goes there. A watched
    // drop is always finished first.
    const activeRow = timed.find((r) => r.dropId === activeEntry?.item.id);
    const takeoverAt = timed
      .map(overAt)
      .filter((at) => at >= (activeRow ? overAt(activeRow) : cursor))
      .sort((a, b) => a - b)
      .find((at) =>
        queue.some(
          (g) => rankedAbove(g, game) && holdUntil(g) <= at && openEntries(g).some(canEarn),
        ),
      );
    const kept = takeoverAt === undefined ? timed : timed.filter((r) => overAt(r) <= takeoverAt);

    if (kept.length > 0) {
      if (hadTimedGame) rows.push({ kind: "switch", game, at: cursor });
      hadTimedGame = true;
      cursor = Math.max(...kept.map(overAt));
      doneAt = cursor;
    }
    rows.push(...kept);
    for (const row of kept) listed.set(row.dropId, row.readyAt);
    for (const { item } of blocked) {
      rows.push({ ...dropRow(item, null), blockedReason: hints(item)[0] ?? "blocked" });
      listed.set(item.id, null);
    }
    if (kept.length < timed.length) {
      // The rest waits at the game's own rank and keeps the minutes it got.
      for (const row of timed) {
        if (kept.includes(row)) continue;
        const item = itemById.get(row.dropId) as InventoryItem;
        leftMs.set(item.id, Math.min(left(item), (row.readyAt as number) - cursor));
      }
      const behind = queue.findIndex((g) => !rankedAbove(g, game));
      queue.splice(behind < 0 ? queue.length : behind, 0, game);
    }
  }

  // Only while something is watched: otherwise there is no "after that".
  const active = rows.find(
    (r): r is FarmPlanDropRow => r.kind === "drop" && r.dropId === input.activeDrop?.id,
  );
  let nextAssigned = false;
  for (const row of rows) {
    if (row.kind !== "drop" || row.status === "blocked") continue;
    if (row === active) row.status = "watching";
    else if (active && !nextAssigned && !sameGameName(row.game, active.game)) {
      row.status = "next";
      nextAssigned = true;
    }
  }

  return { rows, doneAt };
}
