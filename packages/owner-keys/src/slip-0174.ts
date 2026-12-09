import { hmac } from "@noble/hashes/hmac.js";
import { sha512 } from "@noble/hashes/sha2.js";
import { concatBytes, utf8ToBytes } from "@noble/hashes/utils.js";

import { ALGORITHMS, type Algorithm } from "#/algorithm";
import { type DerivationPath, wireIndex } from "#/path";

const MIN_SEED_BYTES = 16;
const MAX_SEED_BYTES = 64;
const HALF_BYTES = 32;
const HARDENED_PADDING = new Uint8Array([0]);
const SP800_108_SEPARATOR = new Uint8Array([0]);

declare const keySeedBrand: unique symbol;

/** The key generation seed ξ of FIPS 204. `expandKeySeed` and `storedKeySeed` build one. */
export type KeySeed = Uint8Array & { readonly [keySeedBrand]: true };

/** The node key and chain code of one level of the hierarchy. */
export interface Node {
  readonly key: Uint8Array;
  readonly chainCode: Uint8Array;
}

const uint32BigEndian = (value: number): Uint8Array => {
  const bytes = new Uint8Array(4);
  new DataView(bytes.buffer).setUint32(0, value, false);
  return bytes;
};

const splitHalves = (digest: Uint8Array): Node => ({
  key: digest.slice(0, HALF_BYTES),
  chainCode: digest.slice(HALF_BYTES),
});

/** The master node: HMAC-SHA512 keyed with the algorithm label over the BIP39 seed. */
export const masterNode = (seed: Uint8Array, algorithm: Algorithm): Node => {
  if (seed.length < MIN_SEED_BYTES || seed.length > MAX_SEED_BYTES) {
    throw new RangeError(`The seed must be ${MIN_SEED_BYTES} to ${MAX_SEED_BYTES} bytes.`);
  }

  const label = utf8ToBytes(ALGORITHMS[algorithm].masterKeyLabel);
  return splitHalves(hmac(sha512, label, seed));
};

/** Hardened child derivation. Every byte string is a valid key, so no retry exists. */
export const hardenedChild = (parent: Node, hardenedIndex: number): Node =>
  splitHalves(
    hmac(
      sha512,
      parent.chainCode,
      concatBytes(HARDENED_PADDING, parent.key, uint32BigEndian(wireIndex(hardenedIndex)))
    )
  );

export const deriveNode = (seed: Uint8Array, algorithm: Algorithm, path: DerivationPath): Node =>
  path.hardenedIndexes.reduce(hardenedChild, masterNode(seed, algorithm));

/** SP 800-108 counter mode with HMAC-SHA512, an empty label and an empty context. */
export const expandKeySeed = (node: Node, algorithm: Algorithm): KeySeed => {
  const length = ALGORITHMS[algorithm].keySeedLength;
  const lengthInBits = uint32BigEndian(8 * length);
  const blockCount = Math.ceil(length / sha512.outputLen);
  const blocks = Array.from({ length: blockCount }, (_, block) =>
    hmac(
      sha512,
      node.key,
      concatBytes(uint32BigEndian(block + 1), SP800_108_SEPARATOR, lengthInBits)
    )
  );

  return concatBytes(...blocks).slice(0, length) as KeySeed;
};

/**
 * Reads back a seed that a wallet stored. The stored bytes are used in place, so the caller can
 * erase them after use. The length must match the algorithm.
 */
export const storedKeySeed = (bytes: Uint8Array, algorithm: Algorithm): KeySeed => {
  const length = ALGORITHMS[algorithm].keySeedLength;
  if (bytes.length !== length) {
    throw new RangeError(`The ${algorithm} seed must be ${length} bytes.`);
  }

  return bytes as KeySeed;
};
