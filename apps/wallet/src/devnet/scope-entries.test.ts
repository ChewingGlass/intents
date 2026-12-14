// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import { DEFAULT_ENTRIES, entryRefusal } from "@/devnet/scope-entries";

describe("custom entries", () => {
  it("refuses a list without an entry that allows scope.widen", () => {
    expect(entryRefusal(["org:solana.org"])).toMatch(/scope\.widen/);
    expect(entryRefusal([])).toMatch(/scope\.widen/);
  });

  it("accepts the defaults and a list with a widening entry", () => {
    expect(entryRefusal(DEFAULT_ENTRIES)).toBeNull();
    expect(entryRefusal(["interface:chewing.glass/scope.widen@^1"])).toBeNull();
  });
});
