import { describe, expect, it } from "vitest";
import { DropChannelRestriction } from "./dropDomain";

describe("DropChannelRestriction", () => {
  it("allows any channel when no constraints are configured", () => {
    const restriction = new DropChannelRestriction();
    expect(restriction.allowsChannel({ id: "1", login: "alpha" })).toBe(true);
  });

  it("matches channels by normalized id/login constraints", () => {
    const restriction = new DropChannelRestriction({
      ids: [" 123 "],
      logins: [" Alpha "],
    });
    expect(restriction.allowsChannel({ id: "123", login: "nope" })).toBe(true);
    expect(restriction.allowsChannel({ id: "999", login: "alpha" })).toBe(true);
    expect(restriction.allowsChannel({ id: "999", login: "beta" })).toBe(false);
  });
});
