import { describe, expect, it } from "vitest";

import { SOL } from "@/tokens";
import { boundQuantity } from "./Preview";

const UNKNOWN = { mint: "coin", symbol: "coin", decimals: null };

describe("the quantity of a bound", () => {
  it("reads base units with the token's own decimals", () => {
    expect(boundQuantity({ kind: "units", units: 50_000_000n, decimals: null }, SOL)).toBe("0.05");
    const ore = { mint: "ore", symbol: "ORE", decimals: 11 };
    expect(boundQuantity({ kind: "units", units: 300_000_000_000n, decimals: null }, ore)).toBe(
      "3"
    );
  });

  it("takes the decimals that the bound states first", () => {
    expect(boundQuantity({ kind: "units", units: 1_000_000n, decimals: 6 }, UNKNOWN)).toBe("1");
  });

  it("counts base units when nothing states the decimals", () => {
    expect(boundQuantity({ kind: "units", units: 7n, decimals: null }, UNKNOWN)).toBe(
      "7 base units of"
    );
  });
});
