import { describe, expect, it } from "vitest";

import {
  checkOwnScopeEntries,
  ownScopeEditPlan,
  permitsScopeWiden,
  restrictsScopeChange,
  scopeEntryChanges,
} from "./own-scope";

const DEFAULTS = ["org:chewing.glass", "org:solana.org"];
const request = (entries: string[]) => ({
  systemWallet: "System1",
  scope: "Scope1",
  defaults: DEFAULTS,
  entries,
  payer: "Payer1",
});

describe("scopeEntryChanges", () => {
  it("lists the added entries and the removed defaults", () => {
    expect(scopeEntryChanges(DEFAULTS, ["org:solana.org", "org:ore.com"])).toEqual({
      add: ["org:ore.com"],
      remove: ["org:chewing.glass"],
    });
  });

  it("is empty for the defaults in any order", () => {
    expect(scopeEntryChanges(DEFAULTS, [...DEFAULTS].reverse())).toEqual({ add: [], remove: [] });
  });
});

describe("permitsScopeWiden", () => {
  it("accepts the three rules that name the widen", () => {
    for (const rule of [
      "org:solana.org",
      "interface:solana.org/scope.widen@^1",
      "impl:solana.org/intents.scope.widen@1.0.0",
    ]) {
      expect(permitsScopeWiden(rule)).toBe(true);
    }
  });

  it("refuses other rules", () => {
    for (const rule of [
      "org:chewing.glass",
      "interface:solana.org/scope.narrow@^1",
      "impl:solana.org/intents.scope.narrow@1.0.0",
      "org:solana.org2",
    ]) {
      expect(permitsScopeWiden(rule)).toBe(false);
    }
  });
});

describe("restrictsScopeChange", () => {
  it("names a deny or a limit of the widen or the narrow, and of their publisher", () => {
    for (const entry of [
      "deny:org:solana.org",
      "deny:interface:solana.org/scope.widen@^1",
      "limit:interface:solana.org/scope.narrow@^1 where scope == x",
      "deny:impl:solana.org/intents.scope.narrow@1.2.0",
    ])
      expect(restrictsScopeChange(entry), entry).toBe(true);

    for (const entry of [
      "org:solana.org",
      "deny:org:ore.com",
      "deny:interface:solana.org/token.transfer@^1",
      "interface:solana.org/scope.widen@^1",
    ])
      expect(restrictsScopeChange(entry), entry).toBe(false);
  });
});

describe("checkOwnScopeEntries", () => {
  it("refuses a set that strands the wallet", () => {
    expect(() => checkOwnScopeEntries(["org:chewing.glass", "org:ore.com"])).toThrow(
      /scope\.widen/
    );
    expect(() => checkOwnScopeEntries([])).toThrow(/scope\.widen/);
  });

  it("accepts a set that keeps a widening entry", () => {
    expect(() => checkOwnScopeEntries(["interface:solana.org/scope.widen@^1"])).not.toThrow();
  });

  it("refuses a restriction of the actions that change the scope", () => {
    expect(() =>
      checkOwnScopeEntries(["org:solana.org", "deny:interface:solana.org/scope.narrow@^1"])
    ).toThrow(/never change/);
    expect(() => checkOwnScopeEntries(["org:solana.org", "deny:org:ore.com"])).not.toThrow();
  });

  it("refuses malformed entries", () => {
    expect(() => checkOwnScopeEntries(["org:solana.org", ""])).toThrow();
    expect(() => checkOwnScopeEntries(["org:solana.org", "org:solana.org"])).toThrow(/twice/);
    expect(() => checkOwnScopeEntries(["org:solana.org", `org:${"a".repeat(213)}`])).toThrow(
      /bytes/
    );
    const longest = `impl:${"o".repeat(64)}/${"n".repeat(128)}@65535.65535.65535`;
    const limited = `limit:${longest} where amount <= 1 and mint == ${"m".repeat(44)}`;
    expect(() => checkOwnScopeEntries(["org:solana.org", limited])).not.toThrow();
  });
});

describe("the own scope edit plan", () => {
  const interfaces = (plan: ReturnType<typeof ownScopeEditPlan>) =>
    plan?.intents.map((intent) => intent.interface);

  it("makes no plan for the defaults", () => {
    expect(ownScopeEditPlan(request(DEFAULTS))).toBeNull();
  });

  it("makes one widen for added entries", () => {
    expect(ownScopeEditPlan(request([...DEFAULTS, "org:ore.com"]))).toEqual({
      spec: "intents@1",
      kind: "plan",
      payers: { fee: "Payer1" },
      intents: [
        {
          interface: "solana.org/scope.widen@^1",
          implementation: "solana.org/intents.scope.widen@^1",
          inputs: { authority: "System1", scope: "Scope1", entries: ["org:ore.com"] },
        },
      ],
    });
  });

  it("makes one narrow for a removed default", () => {
    const narrow = ownScopeEditPlan(request(["org:solana.org"]));

    expect(interfaces(narrow)).toEqual(["solana.org/scope.narrow@^1"]);
    expect(narrow?.intents[0]?.inputs).toEqual({
      authority: "System1",
      scope: "Scope1",
      remove: ["org:chewing.glass"],
    });
  });

  it("signs a widen and a narrow as one plan, widen first, with the rent cap", () => {
    const plan = ownScopeEditPlan({
      ...request(["org:solana.org", "org:ore.com"]),
      maxRent: "3000000",
    });

    expect(interfaces(plan)).toEqual(["solana.org/scope.widen@^1", "solana.org/scope.narrow@^1"]);
    expect(plan?.intents[0]?.inputs.maxRent).toBe("3000000");
    expect(plan?.intents[1]?.inputs.maxRent).toBeUndefined();
  });

  it("refuses to strand the wallet", () => {
    expect(() => ownScopeEditPlan(request(["org:chewing.glass"]))).toThrow(/scope\.widen/);
  });
});
