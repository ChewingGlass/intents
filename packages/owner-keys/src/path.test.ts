import { describe, expect, it } from "vitest";

import { DEFAULT_DERIVATION_PATH, DerivationPath, DerivationPathError } from "#/path";

describe("DerivationPath.parse", () => {
  it("reads hardened segments in each suffix form", () => {
    expect(DerivationPath.parse("m/44'/501h/0H/0'").hardenedIndexes).toEqual([44, 501, 0, 0]);
  });

  it("reads the master path", () => {
    expect(DerivationPath.parse("m").hardenedIndexes).toEqual([]);
  });

  it("refuses a soft segment", () => {
    expect(() => DerivationPath.parse("m/44'/501'/0'/0")).toThrow(/not hardened/);
    expect(() => DerivationPath.parse("m/0")).toThrow(DerivationPathError);
  });

  it("refuses a malformed path", () => {
    for (const text of ["", "44'/0'", "m/", "m//0'", "m/x'", "m/-1'", "m/0'/", "n/0'"]) {
      expect(() => DerivationPath.parse(text), text).toThrow(DerivationPathError);
    }
  });

  it("refuses an index of 2^31 or more", () => {
    expect(DerivationPath.parse("m/2147483647'").hardenedIndexes).toEqual([2_147_483_647]);
    expect(() => DerivationPath.parse("m/2147483648'")).toThrow(/out of range/);
  });

  it("round-trips through its text", () => {
    expect(DEFAULT_DERIVATION_PATH.toString()).toBe("m/44'/501'/0'/0'");
    expect(DerivationPath.parse(DEFAULT_DERIVATION_PATH.toString())).toEqual(
      DEFAULT_DERIVATION_PATH
    );
  });
});
