// biome-ignore-all lint/security/noSecrets: a pinned public test value.
import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, hexToBytes, utf8ToBytes } from "@noble/hashes/utils.js";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import { describe, expect, it } from "vitest";
import { derive } from "#/derive";
import { DEFAULT_DERIVATION_PATH, DerivationPath } from "#/path";
import {
  ML_DSA_44_PUBLIC_KEY_BYTES,
  ML_DSA_44_SIGNATURE_BYTES,
  mlDsa44PublicKey,
  mlDsa44Sign,
  OWNER_ML_DSA_44,
} from "#/signers/ml-dsa-44";
import { BIP39_TEST_MNEMONIC } from "#/test-mnemonic";
import signatures from "./fixtures/ml-dsa-44-signatures.json";

const seed = derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
const signer = {
  ...mlDsa44PublicKey(seed),
  sign: (message: Uint8Array) =>
    mlDsa44Sign(seed, [message]).signed[0]?.signature ?? new Uint8Array(),
};
const text = utf8ToBytes("Send 1 SOL to the treasury.");

describe("ML-DSA-44", () => {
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
    const other = mlDsa44PublicKey(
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

  it("signs each message of one call and names the identity that signed", () => {
    const signed = mlDsa44Sign(seed, [text, utf8ToBytes("Other.")]);

    expect(signed.identity).toEqual(signer.identity);
    expect(signed.kind).toBe(OWNER_ML_DSA_44);
    expect(signed.signed).toHaveLength(2);
    expect(
      signed.signed.every(({ message, signature }) =>
        ml_dsa44.verify(signature, message, signer.publicKey)
      )
    ).toBe(true);
  });

  it("pins the key and the signatures that the Rust verifiers check", () => {
    expect(bytesToHex(signer.publicKey)).toBe(signatures.publicKey);
    expect(
      signatures.signed.every(({ text, signature }) =>
        ml_dsa44.verify(hexToBytes(signature), utf8ToBytes(text), signer.publicKey)
      )
    ).toBe(true);
  });

  it("keeps no secret key in what it returns", () => {
    const returned = [mlDsa44PublicKey(seed), mlDsa44Sign(seed, [text])];

    expect(
      returned.flatMap((value) => Object.values(value)).some((field) => typeof field === "function")
    ).toBe(false);
    expect(Object.keys(returned[0] ?? {}).sort()).toEqual(["identity", "kind", "publicKey"]);
    expect(Object.keys(returned[1] ?? {}).sort()).toEqual(["identity", "kind", "signed"]);
  });
});
