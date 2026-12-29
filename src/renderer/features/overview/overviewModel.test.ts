import { describe, expect, it } from "vitest";
import type { CampaignSummary, InventoryItem } from "@renderer/shared/types";
import {
  buildNeedsYouItems,
  channelInitials,
  heroTimeLeft,
  resolveAutopilotState,
  resolveHeroHeadline,
  resolveHeroState,
} from "./overviewModel";

const drop = (over: Partial<InventoryItem>): InventoryItem => ({
  id: "d1",
  game: "Rust",
  title: "Metal Door Skin",
  requiredMinutes: 180,
  earnedMinutes: 0,
  status: "locked",
  ...over,
});

describe("resolveAutopilotState", () => {
  it("is off while watching is not allowed (signed out)", () => {
    expect(
      resolveAutopilotState({ allowWatching: false, watching: false, autoSelectEnabled: true }),
    ).toBe("off");
  });
  it("is running while watching or while auto-select may pick a channel", () => {
    expect(
      resolveAutopilotState({ allowWatching: true, watching: true, autoSelectEnabled: false }),
    ).toBe("running");
    expect(
      resolveAutopilotState({ allowWatching: true, watching: false, autoSelectEnabled: true }),
    ).toBe("running");
  });
  it("is paused when nothing is watched and auto-select is off", () => {
    expect(
      resolveAutopilotState({ allowWatching: true, watching: false, autoSelectEnabled: false }),
    ).toBe("paused");
  });
});

describe("resolveHeroState", () => {
  const base = {
    autopilot: "running" as const,
    watching: false,
    hasActiveDrop: false,
    activeGame: "Valorant",
    channelsCount: 3,
    channelsLoading: false,
    channelsFailed: false,
    canWatchTarget: true,
    loading: false,
    holding: false,
    dropsFailed: false,
  };
  it("names the hold instead of 'no game has drops' after a stall-stop or in a cooldown", () => {
    // Stall-stop: the target is empty while the game is held.
    expect(resolveHeroState({ ...base, activeGame: "", holding: true })).toBe("idle-hold");
    expect(resolveHeroState({ ...base, activeGame: "", holding: false })).toBe("idle-no-target");
    // A watched channel or a pause still wins.
    expect(resolveHeroState({ ...base, holding: true, watching: true, hasActiveDrop: true })).toBe(
      "earning",
    );
    expect(resolveHeroState({ ...base, holding: true, autopilot: "paused" })).toBe("paused");
  });
  it("is loading while the first data comes in, even before the session is known", () => {
    expect(resolveHeroState({ ...base, loading: true })).toBe("loading");
    expect(resolveHeroState({ ...base, autopilot: "off", loading: true })).toBe("loading");
    expect(resolveHeroState({ ...base, loading: true, canWatchTarget: false })).toBe("loading");
  });
  it("shows a watched channel or a pause even while loading", () => {
    expect(resolveHeroState({ ...base, loading: true, watching: true, hasActiveDrop: true })).toBe(
      "earning",
    );
    expect(resolveHeroState({ ...base, loading: true, autopilot: "paused" })).toBe("paused");
  });
  it("earns while a drop is being watched", () => {
    expect(resolveHeroState({ ...base, watching: true, hasActiveDrop: true })).toBe("earning");
  });
  it("says paused before anything else", () => {
    expect(resolveHeroState({ ...base, autopilot: "paused", hasActiveDrop: true })).toBe("paused");
  });
  it("is off while signed out", () => {
    expect(resolveHeroState({ ...base, autopilot: "off" })).toBe("off");
  });
  it("flags a watched channel that earns no drop", () => {
    expect(resolveHeroState({ ...base, watching: true })).toBe("watching-no-drop");
  });
  it("reports a failed channel fetch instead of 'no live channels'", () => {
    expect(resolveHeroState({ ...base, channelsCount: 0, channelsFailed: true })).toBe(
      "idle-channels-error",
    );
  });
  it("says there is nothing to farm when the target game has no watchable drop", () => {
    // Channels are never fetched then, so "no live channels" would be false.
    expect(resolveHeroState({ ...base, channelsCount: 0, canWatchTarget: false })).toBe(
      "idle-nothing-to-farm",
    );
    expect(
      resolveHeroState({ ...base, watching: true, hasActiveDrop: true, canWatchTarget: false }),
    ).toBe("earning");
  });
  it("tells the idle cases apart", () => {
    expect(resolveHeroState({ ...base, activeGame: "" })).toBe("idle-no-target");
    expect(resolveHeroState({ ...base, channelsCount: 0 })).toBe("idle-no-channels");
    expect(resolveHeroState({ ...base, channelsCount: 0, channelsLoading: true })).toBe(
      "idle-starting",
    );
    expect(resolveHeroState(base)).toBe("idle-starting");
  });
  it("says the drops did not load instead of 'nothing to farm'", () => {
    // A failed first load leaves no items and no target.
    const failed = { ...base, activeGame: "", canWatchTarget: false, dropsFailed: true };
    expect(resolveHeroState(failed)).toBe("idle-drops-failed");
    // A pause or a watched channel still wins.
    expect(resolveHeroState({ ...failed, autopilot: "paused" })).toBe("paused");
    expect(resolveHeroState({ ...failed, watching: true })).toBe("watching-no-drop");
  });
});

describe("heroTimeLeft", () => {
  it("stays in minutes under an hour", () => {
    expect(heroTimeLeft(40)).toEqual({ key: "overview.hero.minLeft", vars: { min: 40 } });
    expect(heroTimeLeft(59)).toEqual({ key: "overview.hero.minLeft", vars: { min: 59 } });
  });
  it("uses hours and minutes from an hour up, like the plan", () => {
    expect(heroTimeLeft(60)).toEqual({ key: "overview.hero.timeLeft", vars: { time: "1h" } });
    expect(heroTimeLeft(100)).toEqual({ key: "overview.hero.timeLeft", vars: { time: "1h 40m" } });
    expect(heroTimeLeft(240)).toEqual({ key: "overview.hero.timeLeft", vars: { time: "4h" } });
  });
});

describe("buildNeedsYouItems", () => {
  const now = Date.parse("2026-11-06T12:00:00Z");
  const base = {
    authExpired: false,
    items: [] as InventoryItem[],
    rankedGames: ["Valorant", "Rust"],
    campaigns: [] as CampaignSummary[],
    allowUnlinkedGames: false,
    allowUnlinkedBadgeEmotes: false,
    now,
  };

  it("is empty when nothing needs the user", () => {
    expect(buildNeedsYouItems(base)).toEqual([]);
  });

  it("lists an expired session first", () => {
    const items = buildNeedsYouItems({
      ...base,
      authExpired: true,
      items: [drop({ id: "c", isClaimable: true, earnedMinutes: 180 })],
    });
    expect(items.map((i) => i.kind)).toEqual(["session-expired", "claim"]);
  });

  it("counts drops waiting to be claimed across all games", () => {
    const items = buildNeedsYouItems({
      ...base,
      items: [
        drop({ id: "a", isClaimable: true }),
        drop({ id: "b", game: "Apex", isClaimable: true }),
        drop({ id: "c", isClaimable: true, status: "claimed" }),
      ],
    });
    expect(items).toEqual([{ kind: "claim", count: 2 }]);
  });

  it("asks to link a ranked game whose drops need an account link, once per game", () => {
    const items = buildNeedsYouItems({
      ...base,
      campaigns: [
        { id: "camp-r", name: "Rust S1", game: "Rust", accountLinkUrl: "https://link.example" },
      ],
      items: [
        drop({ id: "r1", campaignId: "camp-r", blockingReasonHints: ["account_not_linked"] }),
        drop({ id: "r2", campaignId: "camp-r", title: "Hoodie", linked: false }),
        drop({ id: "x", game: "Apex", linked: false }),
      ],
    });
    expect(items).toEqual([
      {
        kind: "link",
        game: "Rust",
        dropTitle: "Metal Door Skin",
        moreCount: 1,
        linkUrl: "https://link.example",
      },
    ]);
  });

  it("matches ranked names regardless of case", () => {
    const items = buildNeedsYouItems({
      ...base,
      rankedGames: ["rust"],
      items: [drop({ linked: false })],
    });
    expect(items[0]).toMatchObject({ kind: "link", game: "Rust" });
  });

  it("drops a link prompt once its campaign has ended by the given now", () => {
    const items = [drop({ linked: false, endsAt: "2026-11-06T12:30:00Z" })];
    expect(buildNeedsYouItems({ ...base, items })).toHaveLength(1);
    expect(buildNeedsYouItems({ ...base, items, now: now + 60 * 60_000 })).toEqual([]);
  });

  it("skips claimed, expired and allowed-unlinked drops", () => {
    const linkable = [
      drop({ id: "a", linked: false, status: "claimed" }),
      drop({ id: "b", linked: false, endsAt: "2026-11-05T00:00:00Z" }),
      drop({ id: "c", linked: false, blockingReasonHints: ["campaign_expired"] }),
    ];
    expect(buildNeedsYouItems({ ...base, items: linkable })).toEqual([]);
    expect(
      buildNeedsYouItems({ ...base, allowUnlinkedGames: true, items: [drop({ linked: false })] }),
    ).toEqual([]);
  });

  it("asks for the link of a fully watched drop even when unlinked games are farmed", () => {
    const items = buildNeedsYouItems({
      ...base,
      allowUnlinkedGames: true,
      items: [
        drop({ id: "open", linked: false }),
        drop({ id: "done", title: "Hoodie", linked: false, earnedMinutes: 180 }),
      ],
    });
    // Nothing to claim: Twitch hands the watched drop out only to a linked account.
    expect(items).toEqual([{ kind: "link", game: "Rust", dropTitle: "Hoodie", moreCount: 0 }]);
  });
});

describe("buildNeedsYouItems with the badge and emote setting", () => {
  const input = {
    authExpired: false,
    rankedGames: ["Rust"],
    campaigns: [] as CampaignSummary[],
    allowUnlinkedGames: false,
    now: Date.parse("2026-11-06T12:00:00Z"),
  };
  const badge = drop({ id: "badge", title: "Badge", linked: false, campaignHasBadgeOrEmote: true });
  const skin = drop({ id: "skin", linked: false });

  it("asks for no link for campaigns the setting farms anyway", () => {
    const of = (allowUnlinkedBadgeEmotes: boolean, items: InventoryItem[]) =>
      buildNeedsYouItems({ ...input, allowUnlinkedBadgeEmotes, items });
    expect(of(false, [badge])).toMatchObject([{ kind: "link", dropTitle: "Badge" }]);
    expect(of(true, [badge])).toEqual([]);
    // Other campaigns of the game still need the link.
    expect(of(true, [badge, skin])).toMatchObject([
      { kind: "link", dropTitle: "Metal Door Skin", moreCount: 0 },
    ]);
  });
});

describe("channelInitials", () => {
  it("takes the first letters of the first two words", () => {
    expect(channelInitials("AgentZero")).toBe("AZ");
    expect(channelInitials("spikeplant_tv")).toBe("ST");
    expect(channelInitials("night owl aim")).toBe("NO");
  });
  it("falls back to the first two letters of a single word", () => {
    expect(channelInitials("shroud")).toBe("SH");
    expect(channelInitials("x")).toBe("X");
    expect(channelInitials("")).toBe("?");
  });
});

describe("resolveHeroHeadline", () => {
  const base = {
    state: "earning" as const,
    recovering: false,
    hasEta: true,
    hasDrop: true,
  };

  it("names the clock only while earning with a known ETA", () => {
    expect(resolveHeroHeadline(base)).toBe("ready-around");
  });

  it("says the drop is being earned when there is no ETA", () => {
    expect(resolveHeroHeadline({ ...base, hasEta: false })).toBe("being-earned");
  });

  it("drops the clock while the engine recovers from a stall, even with an ETA", () => {
    expect(resolveHeroHeadline({ ...base, recovering: true })).toBe("recovering");
  });

  it("shows no clock while paused", () => {
    expect(resolveHeroHeadline({ ...base, state: "paused", hasEta: false })).toBe("paused");
    // A stale ETA never brings the clock back while paused.
    expect(resolveHeroHeadline({ ...base, state: "paused" })).toBe("paused");
  });

  it("falls back to the plain title when idle or without a drop", () => {
    expect(resolveHeroHeadline({ ...base, state: "idle-starting" })).toBe("title");
    expect(resolveHeroHeadline({ ...base, state: "watching-no-drop" })).toBe("title");
    expect(resolveHeroHeadline({ ...base, hasDrop: false })).toBe("title");
    expect(resolveHeroHeadline({ ...base, state: "paused", hasDrop: false })).toBe("title");
  });
});
