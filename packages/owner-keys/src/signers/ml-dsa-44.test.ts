// biome-ignore-all lint/security/noSecrets: a pinned public test value.
import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils.js";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import { describe, expect, it } from "vitest";

import { derive } from "#/derive";
import { DEFAULT_DERIVATION_PATH, DerivationPath } from "#/path";
import {
  ML_DSA_44_PUBLIC_KEY_BYTES,
  ML_DSA_44_SIGNATURE_BYTES,
  mlDsa44Signer,
  OWNER_ML_DSA_44,
} from "#/signers/ml-dsa-44";
import { BIP39_TEST_MNEMONIC } from "#/test-mnemonic";

const signer = mlDsa44Signer(derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH));
const text = utf8ToBytes("Send 1 SOL to the treasury.");

describe("mlDsa44Signer", () => {
  it("pins the public key hash of the BIP39 test mnemonic at the default path", () => {
    expect(bytesToHex(signer.identity)).toBe(
      "5fe9ed26cd0f5b2709da7c3566665e51b074d7a8263d323055e1c9a331230756"
    );
  });

  it("names the kind and hashes the public key into the identity", () => {
    expect(signer.kind).toBe(OWNER_ML_DSA_44);
    expect(signer.kind).toBe(1);
    expect(signer.identity).toEqual(sha256(signer.publicKey));
  });

  it("has a 1,312 byte public key and signs 2,420 bytes", () => {
    expect(signer.publicKey).toHaveLength(ML_DSA_44_PUBLIC_KEY_BYTES);
    expect(ML_DSA_44_PUBLIC_KEY_BYTES).toBe(1312);
    expect(signer.sign(text)).toHaveLength(ML_DSA_44_SIGNATURE_BYTES);
    expect(ML_DSA_44_SIGNATURE_BYTES).toBe(2420);
  });

  it("signs a message that the public key verifies", () => {
    const signature = signer.sign(text);

    expect(ml_dsa44.verify(signature, text, signer.publicKey)).toBe(true);
  });

  it("refuses a signature over another message or by another key", () => {
    const signature = signer.sign(text);
    const other = mlDsa44Signer(
      derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DerivationPath.parse("m/44'/501'/1'/0'"))
    );

    expect(ml_dsa44.verify(signature, utf8ToBytes("Other."), signer.publicKey)).toBe(false);
    expect(ml_dsa44.verify(signature, text, other.publicKey)).toBe(false);
  });

  it("signs with an empty context", () => {
    const signature = signer.sign(text);

    expect(ml_dsa44.verify(signature, text, signer.publicKey, { context: new Uint8Array() })).toBe(
      true
    );
    expect(
      ml_dsa44.verify(signature, text, signer.publicKey, { context: new Uint8Array([1]) })
    ).toBe(false);
  });
});
