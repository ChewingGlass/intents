import { describe, expect, it } from "vitest";

import { parseDecimal, parseWhole } from "./decimal";

describe("parseDecimal", () => {
  it("names empty text, whitespace and nothing else as empty", () => {
    expect(parseDecimal("")).toEqual({ kind: "empty" });
    expect(parseDecimal("   ")).toEqual({ kind: "empty" });
  });

  it.each([".", "-", "-1", "+1", "1e3", "1.2.3", "..", "a", "0x1", "1,5", " . "])(
    "rejects %j",
    (text) => {
      expect(parseDecimal(text)).toEqual({ kind: "invalid" });
    }
  );

  it.each([
    ["0", "0", "", "0"],
    ["12", "12", "", "12"],
    ["0.", "0", "", "0"],
    [".5", "0", "5", "0.5"],
    ["1.50", "1", "50", "1.50"],
    [" 2.5 ", "2", "5", "2.5"],
  ])("reads %j", (text, whole, fraction, canonical) => {
    expect(parseDecimal(text)).toEqual({ kind: "valid", whole, fraction, text: canonical });
  });

  it("never returns NaN for any prefix of a number", () => {
    for (const text of ["", "-", ".", "-.", "0.", "0.0", "0.00", "0.001", "0.0015"]) {
      expect(JSON.stringify(parseDecimal(text))).not.toMatch(/NaN|undefined/);
    }
  });
});

describe("parseWhole", () => {
  it("takes digits only", () => {
    expect(parseWhole("42")).toEqual({ kind: "valid", whole: "42", fraction: "", text: "42" });
    expect(parseWhole("")).toEqual({ kind: "empty" });
    expect(parseWhole("4.")).toEqual({ kind: "invalid" });
    expect(parseWhole("4.2")).toEqual({ kind: "invalid" });
    expect(parseWhole("-")).toEqual({ kind: "invalid" });
  });
});
