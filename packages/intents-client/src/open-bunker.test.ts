import { describe, expect, it } from "vitest";

import { bunkerName, openBunkerFunding, openBunkerPlan, scopeName } from "./open-bunker";

const DEFAULTS = ["org:solana.org", "org:chewing.glass"];

describe("openBunkerPlan", () => {
  it("opens the bunker alone for the default scope", () => {
    const plan = openBunkerPlan({ systemWallet: "System1", index: 2, payer: "Payer1" });

    expect(plan.intents).toEqual([
      {
        interface: "solana.org/bunker.open@^2",
        implementation: "solana.org/intents.bunker.open@^2",
        inputs: { owner: "System1", name: "Bunker 2", scopeName: "Bunker 2 scope" },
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
        entries: ["org:solana.org", "org:ore.com"],
      },
    });

    expect(plan.intents.map((intent) => intent.interface)).toEqual([
      "solana.org/bunker.open@^2",
      "solana.org/scope.widen@^1",
      "solana.org/scope.narrow@^1",
    ]);
    expect(plan.intents[0]?.inputs.name).toBe("Savings");
    expect(plan.intents[0]?.inputs.scopeName).toBe("Savings scope");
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

describe("scopeName", () => {
  it("names the scope after the bunker while the label fits in 30 bytes", () => {
    expect(scopeName("x".repeat(24), 7)).toBe(`${"x".repeat(24)} scope`);
    expect(scopeName("x".repeat(25), 7)).toBe("Bunker 7 scope");
  });

  it("never gives the label of the bunker", () => {
    const name = `${"x".repeat(24)} scope`;

    expect(scopeName(name, 0)).toBe("Bunker 0 scope");
  });
});

it("names a bunker after its index", () => {
  expect(bunkerName(3)).toBe("Bunker 3");
});
