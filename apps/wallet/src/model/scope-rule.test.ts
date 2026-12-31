import { describe, expect, it } from "vitest";

import {
  deniedBy,
  entryEffectOf,
  entryText,
  limitsOfEntry,
  parseRule,
  restrictionText,
  ruleOfEntry,
  rulesPermit,
  ruleText,
  scopePermits,
  scopeRulesOf,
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
    const entry = entryText("interface:a.b/c@^1", ["to in label book as wallet", "amount <= 5"]);

    expect(entry).toBe("interface:a.b/c@^1 where to in label book as wallet and amount <= 5");
    expect(ruleOfEntry(entry)).toBe("interface:a.b/c@^1");
    expect(limitsOfEntry(entry)).toEqual(["to in label book as wallet", "amount <= 5"]);
  });
});

describe("a restriction", () => {
  it("prints and reads back in its one form", () => {
    const limit = restrictionText("interface:a.b/c@^1", ["to in label book as wallet"]);
    const deny = restrictionText("org:ore.com", []);

    expect(limit).toBe("limit:interface:a.b/c@^1 where to in label book as wallet");
    expect(deny).toBe("deny:org:ore.com");
    expect(entryEffectOf(limit)).toEqual({
      effect: "limit",
      body: "interface:a.b/c@^1 where to in label book as wallet",
    });
    expect(entryEffectOf(deny)).toEqual({ effect: "deny", body: "org:ore.com" });
    expect(entryEffectOf("org:ore.com").effect).toBe("allow");
    expect(ruleOfEntry(limit)).toBe("interface:a.b/c@^1");
    expect(limitsOfEntry(limit)).toEqual(["to in label book as wallet"]);
  });

  it("permits nothing, and a deny refuses what an allow rule permits", () => {
    expect(
      rulesPermit(["deny:org:chewing.glass", "limit:org:chewing.glass where x == 1"], SWAP)
    ).toBe(false);
    expect(deniedBy([`impl:${SWAP.id}@1.2.0`], SWAP)).toBe(true);
    expect(
      scopePermits(
        { allows: ["org:chewing.glass"], denies: ["interface:solana.org/token.swap@^1"] },
        SWAP
      )
    ).toBe(false);
    expect(scopePermits({ allows: ["org:chewing.glass"], denies: ["org:ore.com"] }, SWAP)).toBe(
      true
    );
  });

  it("is a deny only without limits", () => {
    const scope = {
      rules: [{ rule: "org:solana.org" }],
      restrictions: [
        { rule: "org:ore.com", limits: [] },
        { rule: "org:chewing.glass", limits: [{}] },
      ],
    };

    expect(scopeRulesOf(scope)).toEqual({ allows: ["org:solana.org"], denies: ["org:ore.com"] });
  });
});
