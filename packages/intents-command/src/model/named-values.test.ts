import { describe, expect, it } from "vitest";

import { namedValues, SCOPE_LOCK_KIND } from "./named-values";

const PUBLISHERS = [{ name: "chewing.glass", value: "org:chewing.glass", detail: "a publisher" }];

describe("the named values of a label kind", () => {
  it("adds the values that the page read for a label kind", () => {
    const offered = { named: new Map([["registry.organization", PUBLISHERS]]) };

    expect(namedValues("registry.organization", offered)).toEqual(PUBLISHERS);
    expect(namedValues("registry.organization")).toEqual([]);
    expect(namedValues(null, offered)).toEqual([]);
  });

  it("keeps the fixed values of a lock", () => {
    expect(namedValues(SCOPE_LOCK_KIND).map((one) => one.value)).toEqual([
      "editable",
      "narrowOnly",
      "frozen",
    ]);
  });
});
