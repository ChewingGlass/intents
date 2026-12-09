// biome-ignore-all lint/security/noSecrets: a pinned public test value.
import { bytesToHex } from "@noble/hashes/utils.js";
import { describe, expect, it } from "vitest";

import { derive } from "#/derive";
import { DEFAULT_DERIVATION_PATH, DerivationPath } from "#/path";
import { BIP39_TEST_MNEMONIC } from "#/test-mnemonic";

describe("derive", () => {
  it("pins the key seed of the BIP39 test mnemonic at the default path", () => {
    const keySeed = derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);

    expect(bytesToHex(keySeed)).toBe(
      "cbb684ad517869e3d683606b16e16c31ef875756692aa6146f9e66744ed78690"
    );
  });

  it("gives another seed for another path", () => {
    const other = derive(
      BIP39_TEST_MNEMONIC,
      "ML-DSA-44",
      DerivationPath.parse("m/44'/501'/1'/0'")
    );
    const first = derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);

    expect(other).not.toEqual(first);
    expect(other).toHaveLength(32);
  });
});
