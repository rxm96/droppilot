import { describe, expect, it } from "vitest";
import { electronFeed, installerName, pickBundle, tauriFeed } from "./feeds.mjs";

const date = new Date("2026-12-16T12:00:00Z");

describe("pickBundle", () => {
  const setup = "DropPilot_5.0.0_x64-setup.exe";

  it("finds the installer of this version and its signature", () => {
    const files = ["DropPilot_4.9.0_x64-setup.exe", setup, `${setup}.sig`];
    expect(pickBundle(files, "5.0.0")).toEqual({ installer: setup, signature: `${setup}.sig` });
  });

  it("does not take a release candidate for the final version", () => {
    const rc = "DropPilot_5.0.0-rc.1_x64-setup.exe";
    expect(() => pickBundle([rc, `${rc}.sig`], "5.0.0")).toThrow("found 0");
    expect(pickBundle([rc, `${rc}.sig`], "5.0.0-rc.1").installer).toBe(rc);
  });

  it("refuses an unsigned installer", () => {
    expect(() => pickBundle([setup], "5.0.0")).toThrow("not signed");
  });
});

describe("electronFeed", () => {
  it("has the shape electron-updater reads", () => {
    const sha512 =
      "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw==";
    expect(electronFeed({ version: "5.0.0", installer: Buffer.from("abc"), date })).toBe(
      `version: 5.0.0
files:
  - url: DropPilot-Setup-5.0.0.exe
    sha512: ${sha512}
    size: 3
path: DropPilot-Setup-5.0.0.exe
sha512: ${sha512}
releaseDate: '2026-12-16T12:00:00.000Z'
`,
    );
  });
});

describe("tauriFeed", () => {
  it("points at the release's installer with its signature", () => {
    const feed = JSON.parse(tauriFeed({ version: "5.0.0-rc.1", signature: "sig\n", date }));
    expect(feed.version).toBe("5.0.0-rc.1");
    expect(feed.platforms["windows-x86_64"]).toEqual({
      signature: "sig",
      url: `https://github.com/rxm96/droppilot/releases/download/v5.0.0-rc.1/${installerName("5.0.0-rc.1")}`,
    });
  });
});
