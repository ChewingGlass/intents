import { describe, expect, it } from "vitest";

import {
  entryText,
  limitsOfEntry,
  parseRule,
  ruleOfEntry,
  rulesPermit,
  ruleText,
} from "./scope-rule";

const SWAP = {
  id: "chewing.glass/orca.whirlpools.token.swap",
  version: "1.2.0",
  interfaceId: "solana.org/token.swap",
  interfaceMajor: 1,
};

describe("a scope rule", () => {
  it("reads each kind in its canonical form only", () => {
    for (const text of [
      "org:chewing.glass",
      "interface:solana.org/token.swap@^1",
      "impl:chewing.glass/orca.whirlpools.token.swap@1.2.0",
    ])
      expect(ruleText(parseRule(text) ?? { kind: "org", organization: "" })).toBe(text);

    for (const text of [
      "org:",
      "org:a/b",
      "interface:solana.org/token.swap@1",
      "interface:solana.org/token.swap@^01",
      "impl:chewing.glass/x@^1",
      "impl:chewing.glass/x@1.2",
      "ore.com",
    ])
      expect(parseRule(text)).toBeNull();
  });

  it("permits as the registry does: the implementation's publisher, its interface, or itself", () => {
    expect(rulesPermit(["org:chewing.glass"], SWAP)).toBe(true);
    expect(rulesPermit(["org:solana.org"], SWAP)).toBe(false);
    expect(rulesPermit(["interface:solana.org/token.swap@^1"], SWAP)).toBe(true);
    expect(rulesPermit(["interface:solana.org/token.swap@^2"], SWAP)).toBe(false);
    expect(rulesPermit([`impl:${SWAP.id}@1.2.0`], SWAP)).toBe(true);
    expect(rulesPermit([`impl:${SWAP.id}@1.2.1`], SWAP)).toBe(false);
    expect(rulesPermit(["interface:solana.org/token.swap@^1 where amount <= 5"], SWAP)).toBe(true);
  });

  it("splits an entry into its rule and its limits", () => {
    const entry = entryText("interface:a.b/c@^1", ["to in label book", "amount <= 5"]);

    expect(entry).toBe("interface:a.b/c@^1 where to in label book and amount <= 5");
    expect(ruleOfEntry(entry)).toBe("interface:a.b/c@^1");
    expect(limitsOfEntry(entry)).toEqual(["to in label book", "amount <= 5"]);
  });
});
