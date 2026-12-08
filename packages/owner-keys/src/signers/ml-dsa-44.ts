import { sha256 } from "@noble/hashes/sha2.js";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import type { OwnerSigner } from "#/signers/owner-signer";
import type { KeySeed } from "#/slip-0174";

export const OWNER_ML_DSA_44 = 1;
export const ML_DSA_44_PUBLIC_KEY_BYTES = 1312;
export const ML_DSA_44_SIGNATURE_BYTES = 2420;

export interface MlDsa44Signer extends OwnerSigner {
  /** The key that `register_key` stores. The identity is its SHA-256 hash. */
  readonly publicKey: Uint8Array;
}

/** FIPS 204 pure ML-DSA-44 with SHAKE and an empty context. */
export const mlDsa44Signer = (seed: KeySeed): MlDsa44Signer => {
  const { publicKey, secretKey } = ml_dsa44.keygen(seed);

  return {
    kind: OWNER_ML_DSA_44,
    identity: sha256(publicKey),
    publicKey,
    sign: (message) => ml_dsa44.sign(message, secretKey),
  };
};
