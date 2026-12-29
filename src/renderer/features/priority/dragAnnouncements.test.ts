import type { Active, Over } from "@dnd-kit/core";
import { describe, expect, it } from "vitest";
import { gameDragAccessibility } from "./dragAnnouncements";

/** Shows the key and its values, so the test reads what the text is built from. */
const t = (key: string, vars?: Record<string, string | number>) =>
  vars ? `${key} ${JSON.stringify(vars)}` : key;
const games = ["VALORANT", "Rust", "Warframe"];
const active = { id: "VALORANT" } as Active;
const over = { id: "Warframe" } as Over;
const event = { active, over, collisions: null };

describe("gameDragAccessibility", () => {
  const { announcements, screenReaderInstructions } = gameDragAccessibility(t, games);

  it("gives translated instructions", () => {
    expect(screenReaderInstructions.draggable).toBe("games.drag.instructions");
  });

  it("names the game that was picked up", () => {
    expect(announcements.onDragStart({ active })).toBe('games.drag.picked {"game":"VALORANT"}');
  });

  it("says the position the game would take", () => {
    expect(announcements.onDragOver(event)).toBe(
      'games.drag.over {"game":"VALORANT","position":3,"count":3}',
    );
    expect(announcements.onDragEnd(event)).toBe(
      'games.drag.dropped {"game":"VALORANT","position":3,"count":3}',
    );
  });

  it("says nothing while over no game and reports a drop there as cancelled", () => {
    expect(announcements.onDragOver({ ...event, over: null })).toBeUndefined();
    expect(announcements.onDragEnd({ ...event, over: null })).toBe(
      'games.drag.cancelled {"game":"VALORANT"}',
    );
    expect(announcements.onDragCancel(event)).toBe('games.drag.cancelled {"game":"VALORANT"}');
  });
});
