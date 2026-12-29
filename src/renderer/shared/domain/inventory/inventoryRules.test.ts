import { describe, expect, it } from "vitest";
import type { InventoryItem } from "@renderer/shared/types";
import { getCategory } from "@renderer/shared/utils";
import { canEarnDrop, isWatchedDropWaitingForLink } from "./inventoryRules";

const makeItem = (overrides: Partial<InventoryItem> = {}): InventoryItem => ({
  id: "drop-1",
  game: "Game",
  title: "Drop 1",
  requiredMinutes: 60,
  earnedMinutes: 10,
  status: "progress",
  campaignId: "camp-1",
  dropInstanceId: "inst-1",
  ...overrides,
});

describe("isWatchedDropWaitingForLink", () => {
  const watched = (over: Partial<InventoryItem>) => makeItem({ earnedMinutes: 60, ...over });

  it("is a fully watched drop of a game account that is not linked", () => {
    expect(isWatchedDropWaitingForLink(watched({ linked: false }))).toBe(true);
    expect(
      isWatchedDropWaitingForLink(watched({ blockingReasonHints: ["account_not_linked"] })),
    ).toBe(true);
  });

  it("is not a linked, unfinished, claimable or claimed drop", () => {
    expect(isWatchedDropWaitingForLink(watched({ linked: true }))).toBe(false);
    expect(isWatchedDropWaitingForLink(makeItem({ linked: false }))).toBe(false);
    // Twitch's own rewards (badges, emotes) are claimable without a link.
    expect(isWatchedDropWaitingForLink(watched({ linked: false, isClaimable: true }))).toBe(false);
    expect(isWatchedDropWaitingForLink(watched({ linked: false, status: "claimed" }))).toBe(false);
  });
});

describe("canEarnDrop", () => {
  it("allows in-progress drops with remaining watch minutes", () => {
    expect(canEarnDrop(makeItem(), "in-progress")).toBe(true);
  });

  it("blocks claimed, claimable, and zero-minute drops", () => {
    expect(canEarnDrop(makeItem({ status: "claimed" }), "in-progress")).toBe(false);
    expect(canEarnDrop(makeItem({ isClaimable: true }), "in-progress")).toBe(false);
    expect(
      canEarnDrop(makeItem({ requiredMinutes: 0, earnedMinutes: 0, status: "locked" }), "upcoming"),
    ).toBe(false);
  });

  it("allows upcoming drops and rejects hard blockers", () => {
    const upcoming = makeItem({ status: "locked", earnedMinutes: 0 });
    expect(canEarnDrop(upcoming, "upcoming")).toBe(true);
    expect(
      canEarnDrop(
        makeItem({
          status: "locked",
          earnedMinutes: 0,
          blockingReasonHints: ["preconditions_not_met"],
        }),
        "upcoming",
      ),
    ).toBe(false);
  });

  it("treats a missing subscription as a hard watching blocker", () => {
    const item = makeItem({ blockingReasonHints: ["subscription_required"] });
    expect(canEarnDrop(item, "in-progress")).toBe(false);
  });

  it("only earns in the two watchable categories", () => {
    for (const category of ["finished", "not-linked", "expired", "excluded"]) {
      expect(canEarnDrop(makeItem(), category)).toBe(false);
    }
  });
});

describe("fresh campaigns", () => {
  // A DropCampaignDetails drop of an active, account-connected campaign: no `self`, so
  // status "locked" with 0 earned minutes — category "upcoming".
  const fresh = (overrides: Partial<InventoryItem> = {}) =>
    makeItem({
      status: "locked",
      earnedMinutes: 0,
      dropInstanceId: undefined,
      linked: true,
      campaignStatus: "ACTIVE",
      blockingReasonHints: [],
      ...overrides,
    });

  it("makes an active, linked, unblocked 0-minute drop earnable", () => {
    expect(canEarnDrop(fresh(), "upcoming")).toBe(true);
  });

  it("leaves unlinked campaigns to the category: the soft hint does not block", () => {
    const unlinked = fresh({ linked: false, blockingReasonHints: ["account_not_linked"] });
    expect(canEarnDrop(unlinked, "upcoming")).toBe(true);
    expect(canEarnDrop(unlinked, "not-linked")).toBe(false);
  });

  it("keeps not-started, expired and chained drops excluded", () => {
    const blockedCases: Array<Partial<InventoryItem>> = [
      { blocked: true, blockingReasonHints: ["campaign_not_started"] },
      { blocked: true, blockingReasonHints: ["campaign_expired"] },
      { blocked: true, blockingReasonHints: ["missing_prerequisite_drops:drop-0"] },
      { blocked: true, blockingReasonHints: ["preconditions_not_met"] },
      // hard hint alone (e.g. a patched item that lost `blocked`) is still enough
      { blockingReasonHints: ["campaign_not_started"] },
      { blockingReasonHints: ["missing_prerequisite_drops:drop-0"] },
    ];
    for (const overrides of blockedCases) {
      expect(canEarnDrop(fresh(overrides), "upcoming")).toBe(false);
    }
  });

  it("does not turn non-watchable linked drops earnable", () => {
    expect(canEarnDrop(fresh({ requiredMinutes: 0 }), "upcoming")).toBe(false);
  });

  // From the two settings to "is farmed", the way the app goes (getCategory, then canEarnDrop).
  describe("unlinked campaigns are farmed only with their setting", () => {
    const farmed = (item: InventoryItem, badges: boolean, games: boolean) =>
      canEarnDrop(item, getCategory(item, true, badges, games));
    const unlinked = { linked: false, blockingReasonHints: ["account_not_linked"] };
    const states: Array<[string, Partial<InventoryItem>]> = [
      ["never watched (0 minutes)", {}],
      ["already started", { status: "progress", earnedMinutes: 10 }],
    ];

    for (const [name, state] of states) {
      it(`${name}: the badge and emote setting`, () => {
        const badge = fresh({ ...unlinked, ...state, campaignHasBadgeOrEmote: true });
        expect(farmed(badge, false, false)).toBe(false);
        expect(farmed(badge, true, false)).toBe(true);
        expect(farmed(badge, false, true)).toBe(true);
      });

      it(`${name}: the badge setting is only for badge and emote campaigns`, () => {
        const plain = fresh({ ...unlinked, ...state });
        expect(farmed(plain, true, false)).toBe(false);
        expect(farmed(plain, false, true)).toBe(true);
      });
    }

    it("a campaign that has not started is never farmed", () => {
      const notStarted = fresh({
        ...unlinked,
        campaignHasBadgeOrEmote: true,
        blocked: true,
        blockingReasonHints: ["campaign_not_started"],
      });
      expect(farmed(notStarted, true, true)).toBe(false);
    });
  });
});
