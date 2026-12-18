import { describe, expect, it } from "vitest";
import { selectVisibleTargetGame, type WatchEngineState } from "./watchEngine";

const state = (over: Partial<WatchEngineState> = {}): WatchEngineState => ({
  suppressedTargetGame: "",
  suppressionReason: null,
  suppressedAt: null,
  ...over,
});

describe("selectVisibleTargetGame", () => {
  it("shows the target when nothing is suppressed", () => {
    expect(selectVisibleTargetGame(state(), " Rust ")).toBe("Rust");
  });

  it("hides the suppressed target", () => {
    const suppressed = state({ suppressedTargetGame: "Rust", suppressionReason: "manual-stop" });
    expect(selectVisibleTargetGame(suppressed, "Rust")).toBe("");
    expect(selectVisibleTargetGame(suppressed, "Dota 2")).toBe("Dota 2");
  });
});
