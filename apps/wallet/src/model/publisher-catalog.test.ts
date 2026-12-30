import { describe, expect, it } from "vitest";

import { actionNoun, type CatalogAction } from "@/model/publisher-catalog";

describe("actionNoun", () => {
  it.each([
    ["Send … to …", "send"],
    ["Swap … for …", "swap"],
    ["Label … as …", "label"],
  ])("writes %s as %s", (title, noun) => {
    const action = { title, family: "Other" } as CatalogAction;

    expect(actionNoun(action)).toBe(noun);
  });
});
