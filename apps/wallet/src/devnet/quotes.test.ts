import { describe, expect, it } from "vitest";

import { units } from "@/devnet/quotes";

describe("units", () => {
  it("reads a decimal as base units", () => {
    expect(units("1.5", 9)).toBe(1_500_000_000n);
    expect(units("2", 6)).toBe(2_000_000n);
    expect(units("0.000000001", 9)).toBe(1n);
  });

  it("rounds a finer decimal down, so a minimum never rises", () => {
    expect(units("1.0000000009", 9)).toBe(1_000_000_000n);
  });
});
