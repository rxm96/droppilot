import { describe, expect, it } from "vitest";
import type { InventoryItem } from "@renderer/shared/types";
import {
  buildFarmPlan,
  type FarmPlanDropRow,
  type FarmPlanInput,
  type FarmPlanRow,
} from "./farmPlan";

const MIN = 60_000;
const now = new Date(2026, 10, 6, 14, 14).getTime();

function item(partial: Partial<InventoryItem> & { id: string; game: string }): InventoryItem {
  return {
    title: partial.id,
    status: "progress",
    requiredMinutes: 60,
    earnedMinutes: 0,
    linked: true,
    ...partial,
  };
}

// Like getCategory with both "unlinked" settings off.
function withCategories(items: InventoryItem[]): FarmPlanInput["withCategories"] {
  return items.map((it) => ({
    item: it,
    category:
      it.linked === false
        ? "not-linked"
        : it.status === "progress"
          ? "in-progress"
          : it.status === "locked"
            ? "upcoming"
            : "finished",
  }));
}

function plan(items: InventoryItem[], overrides: Partial<FarmPlanInput> = {}) {
  return buildFarmPlan({
    withCategories: withCategories(items),
    gameOrder: [],
    fallbackOrder: [],
    obeyPriority: false,
    activeTargetGame: "Valorant",
    activeDrop: null,
    now,
    ...overrides,
  });
}

const drops = (rows: FarmPlanRow[]) => rows.filter((r): r is FarmPlanDropRow => r.kind === "drop");
const drop = (rows: FarmPlanRow[], id: string) => drops(rows).find((r) => r.dropId === id);

describe("buildFarmPlan", () => {
  it("active drop uses its live eta and is 'watching'", () => {
    const result = plan([item({ id: "pv", game: "Valorant", earnedMinutes: 40 })], {
      activeDrop: { id: "pv", eta: now + 20 * MIN },
    });
    expect(drop(result.rows, "pv")).toMatchObject({ readyAt: now + 20 * MIN, status: "watching" });
  });

  it("drops of one game progress at once", () => {
    const result = plan([
      item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
      item({ id: "pc", game: "Valorant", status: "locked", requiredMinutes: 120 }),
    ]);
    expect(drop(result.rows, "pv")).toMatchObject({ readyAt: now + 20 * MIN, status: "queued" });
    expect(drop(result.rows, "pc")).toMatchObject({ readyAt: now + 120 * MIN, status: "queued" });
  });

  it("tags the watched campaign's drops 'together' and the next game's first drop 'next'", () => {
    const result = plan(
      [
        item({ id: "a", game: "Valorant", campaignId: "c1", earnedMinutes: 40 }),
        item({ id: "b", game: "Valorant", campaignId: "c1", requiredMinutes: 120 }),
        item({ id: "locked", game: "Valorant", campaignId: "c1", status: "locked" }),
        item({ id: "other", game: "Valorant", campaignId: "c2", requiredMinutes: 30 }),
        item({ id: "x", game: "Apex Legends", requiredMinutes: 30 }),
        item({ id: "y", game: "Apex Legends", requiredMinutes: 90 }),
      ],
      {
        gameOrder: ["Valorant", "Apex Legends"],
        activeDrop: { id: "a", eta: now + 20 * MIN },
      },
    );
    const status = (id: string) => drop(result.rows, id)?.status;
    expect(status("a")).toBe("watching");
    expect(status("b")).toBe("together");
    // Twitch credits only drops in progress, not a locked one that may start.
    expect(status("locked")).toBe("queued");
    // Another campaign of the same game is not credited by this watch.
    expect(status("other")).toBe("queued");
    expect(status("x")).toBe("next");
    expect(status("y")).toBe("queued");
  });

  it("tags nothing 'together' when the watched drop has no campaign id", () => {
    const result = plan(
      [item({ id: "a", game: "Valorant" }), item({ id: "b", game: "Valorant" })],
      {
        activeDrop: { id: "a", eta: now + 20 * MIN },
      },
    );
    expect(drop(result.rows, "b")?.status).toBe("queued");
  });

  it("moves a game the engine still holds behind the free ones", () => {
    const items = [
      item({ id: "v", game: "Valorant", earnedMinutes: 40 }),
      item({ id: "a", game: "Apex Legends", requiredMinutes: 30 }),
      item({ id: "r", game: "Rust", requiredMinutes: 30 }),
    ];
    const gameOrder = ["Valorant", "Apex Legends", "Rust"];
    const games = (holds: Record<string, number>) =>
      drops(plan(items, { gameOrder, holds }).rows).map((r) => r.game);
    // Apex is held past the switch at +20m: Rust goes first.
    expect(games({ "apex legends": now + 30 * MIN })).toEqual(["Valorant", "Rust", "Apex Legends"]);
    // The hold ends before the switch: order unchanged.
    expect(games({ "Apex Legends": now + 10 * MIN })).toEqual(["Valorant", "Apex Legends", "Rust"]);
    // Stall-stopped: never picked while anything else is free.
    expect(games({ Valorant: Infinity })).toEqual(["Apex Legends", "Rust", "Valorant"]);
  });

  it("tags nothing 'next' while nothing is watched", () => {
    const result = plan(
      [item({ id: "a", game: "Valorant" }), item({ id: "x", game: "Apex Legends" })],
      { gameOrder: ["Valorant", "Apex Legends"] },
    );
    expect(drops(result.rows).map((r) => r.status)).toEqual(["queued", "queued"]);
  });

  it("next game starts when the previous one is done and gets a switch row", () => {
    const result = plan(
      [
        item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
        item({ id: "pc", game: "Valorant", status: "locked", requiredMinutes: 120 }),
        item({ id: "ls", game: "Apex Legends", earnedMinutes: 90, requiredMinutes: 120 }),
      ],
      { gameOrder: ["Valorant", "Apex Legends"] },
    );
    const switchIndex = result.rows.findIndex((r) => r.kind === "switch");
    expect(result.rows[switchIndex]).toEqual({
      kind: "switch",
      game: "Apex Legends",
      at: now + 120 * MIN,
    });
    expect(result.rows[switchIndex + 1]).toMatchObject({ dropId: "ls", readyAt: now + 150 * MIN });
    expect(result.doneAt).toBe(now + 150 * MIN);
  });

  it("chained drop starts after its prerequisite", () => {
    const result = plan([
      item({ id: "a", game: "Valorant", status: "locked", requiredMinutes: 60 }),
      item({
        id: "b",
        game: "Valorant",
        status: "locked",
        requiredMinutes: 30,
        // Main marks every drop with a hard hint as blocked (service.ts), so
        // real chained drops arrive with blocked: true.
        blocked: true,
        blockingReasonHints: ["missing_prerequisite_drops:a"],
      }),
    ]);
    expect(drop(result.rows, "b")).toMatchObject({ readyAt: now + 90 * MIN, status: "queued" });
  });

  it("finished or claimable drops are not listed as blocked", () => {
    const result = plan([
      item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
      item({ id: "ready", game: "Valorant", earnedMinutes: 60, isClaimable: true }),
      item({ id: "full", game: "Valorant", earnedMinutes: 60 }),
    ]);
    expect(drops(result.rows).map((r) => r.dropId)).toEqual(["pv"]);
  });

  it("other drops of the active game include the live progress since the last poll", () => {
    // Snapshot says pv has 20 min left, but its live eta is 10 min away:
    // 10 min were watched since the poll, and they count for pc too.
    const result = plan(
      [
        item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
        item({ id: "pc", game: "Valorant", earnedMinutes: 0, requiredMinutes: 120 }),
      ],
      { activeDrop: { id: "pv", eta: now + 10 * MIN } },
    );
    expect(drop(result.rows, "pc")?.readyAt).toBe(now + 110 * MIN);
  });

  it("a campaign that ends early ends its game early", () => {
    const result = plan(
      [
        item({ id: "x", game: "Valorant", endsAt: new Date(now + 30 * MIN).toISOString() }),
        item({ id: "y", game: "Apex Legends", requiredMinutes: 10 }),
      ],
      { gameOrder: ["Valorant", "Apex Legends"] },
    );
    expect(result.rows.find((r) => r.kind === "switch")).toMatchObject({ at: now + 30 * MIN });
    expect(drop(result.rows, "y")?.readyAt).toBe(now + 40 * MIN);
  });

  it("blocked rows appear only for games the user ranked", () => {
    const result = plan(
      [
        item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
        item({
          id: "icon",
          game: "Overwatch 2",
          status: "locked",
          linked: false,
          blockingReasonHints: ["account_not_linked"],
        }),
      ],
      { gameOrder: ["Valorant"], fallbackOrder: ["Overwatch 2"], obeyPriority: false },
    );
    expect(drop(result.rows, "icon")).toBeUndefined();
  });

  it("flags drops that cannot finish before endsAt", () => {
    const result = plan([
      item({ id: "x", game: "Valorant", endsAt: new Date(now + 30 * MIN).toISOString() }),
    ]);
    expect(drop(result.rows, "x")?.wontFinishInTime).toBe(true);
  });

  it("blocked-only game adds rows but no time and no switch", () => {
    const result = plan(
      [
        item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
        item({
          id: "door",
          game: "Rust",
          status: "locked",
          linked: false,
          requiredMinutes: 180,
          blockingReasonHints: ["account_not_linked"],
        }),
      ],
      { gameOrder: ["Valorant", "Rust"] },
    );
    expect(drop(result.rows, "door")).toMatchObject({
      status: "blocked",
      blockedReason: "account_not_linked",
      readyAt: null,
    });
    expect(result.rows.some((r) => r.kind === "switch" && r.game === "Rust")).toBe(false);
    expect(result.doneAt).toBe(now + 20 * MIN);
  });

  it("strict mode ignores fallback games", () => {
    const items = [
      item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
      item({ id: "st", game: "Counter-Strike 2", earnedMinutes: 45, requiredMinutes: 90 }),
    ];
    const strict = plan(items, {
      gameOrder: ["Valorant"],
      fallbackOrder: ["Counter-Strike 2"],
      obeyPriority: true,
    });
    expect(drop(strict.rows, "st")).toBeUndefined();
    const loose = plan(items, {
      gameOrder: ["Valorant"],
      fallbackOrder: ["Counter-Strike 2"],
      obeyPriority: false,
    });
    const ids = drops(loose.rows).map((r) => r.dropId);
    expect(ids).toEqual(["pv", "st"]);
  });

  it("ready times follow the given now while nothing is watched", () => {
    // Paused or idle: no live eta, so readyAt is now + remaining minutes. A
    // later now (the minute tick) must move it later, not keep the old anchor.
    const items = [item({ id: "pv", game: "Valorant", earnedMinutes: 40 })];
    expect(drop(plan(items).rows, "pv")?.readyAt).toBe(now + 20 * MIN);
    expect(drop(plan(items, { now: now + 60 * MIN }).rows, "pv")?.readyAt).toBe(now + 80 * MIN);
  });

  it("claimed and expired drops are left out", () => {
    const result = plan([
      item({ id: "done", game: "Valorant", status: "claimed", earnedMinutes: 60 }),
      item({
        id: "old",
        game: "Valorant",
        status: "locked",
        blockingReasonHints: ["campaign_expired"],
      }),
      item({ id: "pv", game: "Valorant", earnedMinutes: 40 }),
    ]);
    expect(drops(result.rows).map((r) => r.dropId)).toEqual(["pv"]);
  });

  describe("a game ranked above the watched one can be farmed again", () => {
    // The user's list is Alpha, Beta. Alpha is on a break, so Beta is watched.
    const items = [
      item({ id: "b1", game: "Beta", campaignId: "c1", earnedMinutes: 20 }),
      item({ id: "b2", game: "Beta", campaignId: "c1", earnedMinutes: 20, requiredMinutes: 120 }),
      item({ id: "b3", game: "Beta", campaignId: "c2" }),
      item({ id: "a1", game: "Alpha" }),
    ];
    const base: Partial<FarmPlanInput> = {
      gameOrder: ["Alpha", "Beta"],
      activeTargetGame: "Beta",
      activeDrop: { id: "b1", eta: now + 40 * MIN },
    };
    const outline = (rows: FarmPlanRow[]) =>
      rows.map((r) => (r.kind === "switch" ? `> ${r.game}` : r.dropId));

    it("goes back after the watched drop and returns to the rest later", () => {
      const result = plan(items, { ...base, holds: { Alpha: now + 27 * MIN } });
      expect(outline(result.rows)).toEqual(["b1", "> Alpha", "a1", "> Beta", "b3", "b2"]);
      expect(result.rows[1]).toEqual({ kind: "switch", game: "Alpha", at: now + 40 * MIN });
      expect(drop(result.rows, "a1")).toMatchObject({ readyAt: now + 100 * MIN, status: "next" });
      expect(result.rows[3]).toEqual({ kind: "switch", game: "Beta", at: now + 100 * MIN });
      // The 40 minutes on Beta counted for its other drops, too.
      expect(drop(result.rows, "b3")).toMatchObject({ readyAt: now + 120 * MIN, status: "queued" });
      expect(drop(result.rows, "b2")).toMatchObject({ readyAt: now + 160 * MIN, status: "queued" });
      expect(result.doneAt).toBe(now + 160 * MIN);
    });

    it("stays for the next drop while the break lasts longer than the watched drop", () => {
      const result = plan(items, { ...base, holds: { Alpha: now + 50 * MIN } });
      // b1 is ready at +40, Alpha is free at +50: Beta is left after b3 (+60).
      expect(outline(result.rows)).toEqual(["b1", "b3", "> Alpha", "a1", "> Beta", "b2"]);
      expect(drop(result.rows, "a1")?.readyAt).toBe(now + 120 * MIN);
      expect(drop(result.rows, "b2")?.readyAt).toBe(now + 160 * MIN);
    });

    it("never leaves in the middle of the watched drop", () => {
      // Alpha is free at once, b3 would be ready before b1: b1 is finished first.
      const quick = [...items.slice(0, 2), item({ id: "b3", game: "Beta", earnedMinutes: 50 })];
      const result = plan([...quick, items[3]], base);
      expect(outline(result.rows)).toEqual(["b3", "b1", "> Alpha", "a1", "> Beta", "b2"]);
    });

    it("keeps the plan when the higher game cannot be farmed", () => {
      const whole = ["b1", "b3", "b2", "> Alpha", "a1"];
      // Stopped after a stall: never free.
      expect(outline(plan(items, { ...base, holds: { Alpha: Infinity } }).rows)).toEqual(whole);
      // Free, but only after the last drop of Beta.
      expect(outline(plan(items, { ...base, holds: { Alpha: now + 130 * MIN } }).rows)).toEqual(
        whole,
      );
      // Nothing to earn there.
      const linkOnly = [
        ...items.slice(0, 3),
        item({ id: "a1", game: "Alpha", blocked: true, blockingReasonHints: ["x"] }),
      ];
      expect(outline(plan(linkOnly, base).rows)).toEqual(["b1", "b3", "b2", "a1"]);
    });

    it("is not left for a game ranked below it or not ranked", () => {
      const others = [
        ...items.slice(0, 3),
        item({ id: "g1", game: "Gamma" }),
        item({ id: "u1", game: "Unranked" }),
      ];
      const result = plan(others, {
        ...base,
        gameOrder: ["Beta", "Gamma"],
        fallbackOrder: ["Unranked"],
      });
      expect(outline(result.rows)).toEqual(["b1", "b3", "b2", "> Gamma", "g1", "> Unranked", "u1"]);
    });

    it("an unranked game comes back before the other unranked ones", () => {
      const result = plan(
        [
          item({ id: "u1", game: "Unranked", earnedMinutes: 20 }),
          item({ id: "u2", game: "Unranked", requiredMinutes: 90 }),
          item({ id: "a1", game: "Alpha" }),
          item({ id: "o1", game: "Other" }),
        ],
        {
          gameOrder: ["Alpha"],
          fallbackOrder: ["Other", "Unranked"],
          activeTargetGame: "Unranked",
          activeDrop: { id: "u1", eta: now + 40 * MIN },
        },
      );
      expect(outline(result.rows)).toEqual([
        "u1",
        "> Alpha",
        "a1",
        "> Unranked",
        "u2",
        "> Other",
        "o1",
      ]);
      expect(drop(result.rows, "u2")?.readyAt).toBe(now + 150 * MIN);
    });

    it("a chained drop keeps counting from its finished prerequisite", () => {
      const chained = item({
        id: "b4",
        game: "Beta",
        status: "locked",
        requiredMinutes: 30,
        blocked: true,
        blockingReasonHints: ["missing_prerequisite_drops:b1"],
      });
      const result = plan([items[0], chained, items[3]], base);
      expect(outline(result.rows)).toEqual(["b1", "> Alpha", "a1", "> Beta", "b4"]);
      expect(drop(result.rows, "b4")?.readyAt).toBe(now + 130 * MIN);
    });
  });

  it("game names match case-insensitively", () => {
    const result = plan([item({ id: "pv", game: "Valorant", earnedMinutes: 40 })], {
      activeTargetGame: "valorant",
      gameOrder: ["VALORANT"],
    });
    expect(drops(result.rows)).toHaveLength(1);
    expect(result.rows.some((r) => r.kind === "switch")).toBe(false);
  });
});
