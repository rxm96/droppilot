import { describe, expect, it } from "vitest";
import { DEFAULT_FONT_PAIR_ID } from "./fontPairs";
import { uiPrefsFrom } from "./theme";

describe("uiPrefsFrom", () => {
  it("takes the stored prefs", () => {
    const p = uiPrefsFrom({ theme: "dark", accent: "#ff5500", fontPair: "modern" });
    expect(p).toMatchObject({ theme: "dark", themeWasSet: true, accent: "#ff5500" });
    expect(p.fontPair).toBe("modern");
  });

  it("falls back for missing or invalid values", () => {
    const p = uiPrefsFrom({ theme: "system", accent: "red", fontPair: 7 });
    expect(p.themeWasSet).toBe(false);
    expect(["light", "dark"]).toContain(p.theme);
    expect(p.accent).toBeNull();
    expect(p.fontPair).toBe(DEFAULT_FONT_PAIR_ID);
    expect(uiPrefsFrom(null).accent).toBeNull();
  });
});
