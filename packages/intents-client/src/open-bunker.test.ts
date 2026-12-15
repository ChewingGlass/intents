import { describe, expect, it } from "vitest";

import { bunkerName, openBunkerFunding, openBunkerPlan, permitsBunkerOpen } from "./open-bunker";

const DEFAULTS = ["org:solana.org", "org:chewing.glass"];

describe("openBunkerPlan", () => {
  it("opens the bunker alone for the default scope", () => {
    const plan = openBunkerPlan({ systemWallet: "System1", index: 2, payer: "Payer1" });

    expect(plan.intents).toEqual([
      {
        interface: "chewing.glass/bunker.open@^1",
        implementation: "chewing.glass/intents.bunker.open@^1",
        inputs: { owner: "System1", name: "Bunker 2" },
      },
    ]);
  });

  it("puts the open step before the widen and the narrow of custom entries", () => {
    const plan = openBunkerPlan({
      systemWallet: "System1",
      index: 0,
      name: " Savings ",
      payer: "Payer1",
      scope: {
        scope: "Scope1",
        defaults: DEFAULTS,
        entries: ["org:chewing.glass", "org:ore.com"],
      },
    });

    expect(plan.intents.map((intent) => intent.interface)).toEqual([
      "chewing.glass/bunker.open@^1",
      "chewing.glass/scope.widen@^1",
      "chewing.glass/scope.narrow@^1",
    ]);
    expect(plan.intents[0]?.inputs.name).toBe("Savings");
  });

  it("refuses an empty name and a name past the label limit", () => {
    const open = (name: string) => () =>
      openBunkerPlan({ systemWallet: "System1", index: 0, name, payer: "Payer1" });

    expect(open("  ")).toThrow();
    expect(open("x".repeat(31))).toThrow();
    expect(open("x".repeat(30))).not.toThrow();
  });
});

describe("openBunkerFunding", () => {
  it("adds the rent of the book and of each added entry to the fee allowance", () => {
    expect(openBunkerFunding({ labelBook: 100n, entry: 10n, addedEntries: 2 })).toBe(
      120n + 5_000_000n
    );
  });
});

describe("permitsBunkerOpen", () => {
  it("accepts the organization, the interface and the implementation", () => {
    expect(permitsBunkerOpen(["org:chewing.glass"])).toBe(true);
    expect(permitsBunkerOpen(["interface:chewing.glass/bunker.open@^1"])).toBe(true);
    expect(permitsBunkerOpen(["impl:chewing.glass/intents.bunker.open@1.0.0"])).toBe(true);
  });

  it("refuses a scope that names neither", () => {
    expect(permitsBunkerOpen(["org:solana.org", "org:ore.com"])).toBe(false);
  });
});

it("names a bunker after its index", () => {
  expect(bunkerName(3)).toBe("Bunker 3");
});
