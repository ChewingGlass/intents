import { describe, expect, it } from "vitest";

import { holdingChanges, SOL, unitsText } from "./tokens";

const holding = (mint: string, symbol: string, amount: number, units: string) => ({
  ...SOL,
  mint,
  symbol,
  amount,
  units,
});

describe("tokens", () => {
  it("writes base units with every digit that they hold", () => {
    expect(unitsText(1286700000n, 9)).toBe("1.2867");
    expect(unitsText(22297n, 6)).toBe("0.022297");
    expect(unitsText(5n, 0)).toBe("5");
    expect(unitsText(-1000n, 3)).toBe("-1");
  });

  it("lists the balances that changed, and a new token from zero", () => {
    const before = [holding("a", "SOL", 2.5744, "2574400000"), holding("b", "JTO", 1, "1")];
    const after = [
      holding("a", "SOL", 2.5734, "2573400000"),
      holding("b", "JTO", 1, "1"),
      holding("c", "USDC", 0.02, "20000"),
    ];
    expect(holdingChanges(before, after)).toEqual([
      { mint: "a", symbol: "SOL", before: 2.5744, after: 2.5734 },
      { mint: "c", symbol: "USDC", before: 0, after: 0.02 },
    ]);
    expect(holdingChanges(before, before)).toEqual([]);
  });
});
