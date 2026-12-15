import { describe, expect, it } from "vitest";

import {
  checkOwnScopeEntries,
  ownScopeEditPlan,
  permitsScopeWiden,
  scopeEntryChanges,
} from "./own-scope";

const DEFAULTS = ["org:solana.org", "org:chewing.glass"];
const request = (entries: string[]) => ({
  systemWallet: "System1",
  scope: "Scope1",
  defaults: DEFAULTS,
  entries,
  payer: "Payer1",
});

describe("scopeEntryChanges", () => {
  it("lists the added entries and the removed defaults", () => {
    expect(scopeEntryChanges(DEFAULTS, ["org:chewing.glass", "org:ore.com"])).toEqual({
      add: ["org:ore.com"],
      remove: ["org:solana.org"],
    });
  });

  it("is empty for the defaults in any order", () => {
    expect(scopeEntryChanges(DEFAULTS, [...DEFAULTS].reverse())).toEqual({ add: [], remove: [] });
  });
});

describe("permitsScopeWiden", () => {
  it("accepts the three rules that name the widen", () => {
    for (const rule of [
      "org:chewing.glass",
      "interface:chewing.glass/scope.widen@^1",
      "impl:chewing.glass/intents.scope.widen@1.0.0",
    ]) {
      expect(permitsScopeWiden(rule)).toBe(true);
    }
  });

  it("refuses other rules", () => {
    for (const rule of [
      "org:solana.org",
      "interface:chewing.glass/scope.narrow@^1",
      "impl:chewing.glass/intents.scope.narrow@1.0.0",
      "org:chewing.glass2",
    ]) {
      expect(permitsScopeWiden(rule)).toBe(false);
    }
  });
});

describe("checkOwnScopeEntries", () => {
  it("refuses a set that strands the wallet", () => {
    expect(() => checkOwnScopeEntries(["org:solana.org", "org:ore.com"])).toThrow(/scope\.widen/);
    expect(() => checkOwnScopeEntries([])).toThrow(/scope\.widen/);
  });

  it("accepts a set that keeps a widening entry", () => {
    expect(() => checkOwnScopeEntries(["interface:chewing.glass/scope.widen@^1"])).not.toThrow();
  });

  it("refuses malformed entries", () => {
    expect(() => checkOwnScopeEntries(["org:chewing.glass", ""])).toThrow();
    expect(() => checkOwnScopeEntries(["org:chewing.glass", "org:chewing.glass"])).toThrow(/twice/);
    expect(() => checkOwnScopeEntries(["org:chewing.glass", `org:${"a".repeat(100)}`])).toThrow(
      /bytes/
    );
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
          interface: "chewing.glass/scope.widen@^1",
          implementation: "chewing.glass/intents.scope.widen@^1",
          inputs: { authority: "System1", scope: "Scope1", entries: ["org:ore.com"] },
        },
      ],
    });
  });

  it("makes one narrow for a removed default", () => {
    const narrow = ownScopeEditPlan(request(["org:chewing.glass"]));

    expect(interfaces(narrow)).toEqual(["chewing.glass/scope.narrow@^1"]);
    expect(narrow?.intents[0]?.inputs).toEqual({
      authority: "System1",
      scope: "Scope1",
      remove: ["org:solana.org"],
    });
  });

  it("signs a widen and a narrow as one plan, widen first, with the rent cap", () => {
    const plan = ownScopeEditPlan({
      ...request(["org:chewing.glass", "org:ore.com"]),
      maxRent: "3000000",
    });

    expect(interfaces(plan)).toEqual([
      "chewing.glass/scope.widen@^1",
      "chewing.glass/scope.narrow@^1",
    ]);
    expect(plan?.intents[0]?.inputs.maxRent).toBe("3000000");
    expect(plan?.intents[1]?.inputs.maxRent).toBeUndefined();
  });

  it("refuses to strand the wallet", () => {
    expect(() => ownScopeEditPlan(request(["org:solana.org"]))).toThrow(/scope\.widen/);
  });
});
