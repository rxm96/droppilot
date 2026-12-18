import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { sectionBody } from "./rules.mjs";

// A broken heading otherwise only shows when a release is started.
describe("CHANGELOG.md", () => {
  const changelog = readFileSync(new URL("../../CHANGELOG.md", import.meta.url), "utf8");

  it("has an Unreleased section and one for the last stable version", () => {
    expect(sectionBody(changelog, "Unreleased")).not.toBeNull();
    const stable = changelog.match(/^## \[(\d+\.\d+\.\d+)\]/m);
    expect(sectionBody(changelog, stable?.[1] ?? "")).not.toBe("");
  });

  // Two pull requests that both add a heading leave it there twice.
  it("names each kind of change once in the Unreleased notes", () => {
    const headings = sectionBody(changelog, "Unreleased").match(/^### .+$/gm) ?? [];
    expect(headings).toEqual([...new Set(headings)]);
  });

  // The app shows the notes as plain text, also versions that cannot strip markup.
  it("has no inline Markdown in the Unreleased notes", () => {
    expect(sectionBody(changelog, "Unreleased")).not.toMatch(/\*\*|`|\]\(/);
  });
});
