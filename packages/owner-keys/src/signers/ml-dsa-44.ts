import { sha256 } from "@noble/hashes/sha2.js";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import type { OwnerIdentity } from "#/signers/owner-signer";
import type { KeySeed } from "#/slip-0174";

export const OWNER_ML_DSA_44 = 1;
export const ML_DSA_44_PUBLIC_KEY_BYTES = 1312;
export const ML_DSA_44_SIGNATURE_BYTES = 2420;

export interface MlDsa44PublicKey extends OwnerIdentity {
  /** The key that `register_key` stores. The identity is its SHA-256 hash. */
  readonly publicKey: Uint8Array;
}

export interface SignedMessage {
  readonly message: Uint8Array;
  readonly signature: Uint8Array;
}

export interface MlDsa44Signatures extends OwnerIdentity {
  /** One for each message, in order. */
  readonly signed: readonly SignedMessage[];
}

/**
 * Each call derives the key pair from the seed and zeroes the secret key before it returns, so no
 * value keeps a secret past one call. Noble can copy the key inside `keygen` and `sign`, and this
 * code cannot reach those copies.
 */
const withKeyPair = <T>(
  seed: KeySeed,
  use: (publicKey: Uint8Array, secretKey: Uint8Array) => T
): T => {
  const { publicKey, secretKey } = ml_dsa44.keygen(seed);
  try {
    return use(publicKey, secretKey);
  } finally {
    secretKey.fill(0);
  }
};

/** The public key of the seed. FIPS 204 ML-DSA-44 with SHAKE. */
export const mlDsa44PublicKey = (seed: KeySeed): MlDsa44PublicKey =>
  withKeyPair(seed, (publicKey) => ({
    kind: OWNER_ML_DSA_44,
    identity: sha256(publicKey),
    publicKey,
  }));

/** Pure ML-DSA-44 signatures of `messages` with an empty context, and the identity that signed. */
export const mlDsa44Sign = (seed: KeySeed, messages: readonly Uint8Array[]): MlDsa44Signatures =>
  withKeyPair(seed, (publicKey, secretKey) => ({
    kind: OWNER_ML_DSA_44,
    identity: sha256(publicKey),
    signed: messages.map((message) => ({ message, signature: ml_dsa44.sign(message, secretKey) })),
  }));
