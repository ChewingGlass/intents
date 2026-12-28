import { describe, expect, it } from "vitest";

import { holdingChanges, SOL } from "./tokens";

const holding = (mint: string, symbol: string, amount: number, units: string) => ({
  ...SOL,
  mint,
  symbol,
  amount,
  units,
});

describe("tokens", () => {
  it("lists the balances that changed, and a new token from zero", () => {
    const before = [holding("a", "SOL", 2.5744, "2574400000"), holding("b", "JTO", 1, "1")];
    const after = [
      holding("a", "SOL", 2.5734, "2573400000"),
      holding("b", "JTO", 1, "1"),
      holding("c", "USDC", 0.02, "20000"),
    ];
    expect(holdingChanges(before, after)).toEqual([
      { mint: "a", symbol: "SOL", decimals: 9, before: 2574400000n, after: 2573400000n },
      { mint: "c", symbol: "USDC", decimals: 9, before: 0n, after: 20000n },
    ]);
    expect(holdingChanges(before, before)).toEqual([]);
  });
});
