import { describe, expect, it } from "vitest";

import { slotStep } from "#/model/grammar";
import { baseUnits } from "#/problems";
import { typedValue } from "./values";

const SLOT = { acting: { earlier: [] } } as never;

describe("typed amounts and integers", () => {
  const amount = slotStep("minTokens", "minTokens", {
    kind: "amount",
    base: "u64",
    list: false,
  } as never);
  const small = slotStep("decimals", "decimals", {
    kind: "integer",
    base: "u8",
    list: false,
  } as never);

  it("sends no text to the service for empty input", () => {
    expect(typedValue(amount, "", SLOT)).toBeNull();
    expect(typedValue(small, "", SLOT)).toBeNull();
  });

  it("writes a partial decimal in its canonical form", () => {
    expect(typedValue(amount, "0.", SLOT)).toEqual({ decimal: "0" });
    expect(typedValue(amount, ".5", SLOT)).toEqual({ decimal: "0.5" });
    expect(typedValue(amount, "1.25", SLOT)).toEqual({ decimal: "1.25" });
  });

  it("keeps invalid text as text, never NaN", () => {
    expect(typedValue(amount, ".", SLOT)).toEqual({ decimal: "." });
  });

  it("converts only valid decimals to base units", () => {
    expect(baseUnits("", 9)).toBeNull();
    expect(baseUnits(".", 9)).toBeNull();
    expect(baseUnits("-", 9)).toBeNull();
    expect(baseUnits("0.", 9)).toBe(0n);
    expect(baseUnits(".5", 9)).toBe(500_000_000n);
    expect(baseUnits("0.0015", 9)).toBe(1_500_000n);
  });
});
