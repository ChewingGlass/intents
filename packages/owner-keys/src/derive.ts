import { mnemonicToSeedSync } from "@scure/bip39";

import type { Algorithm } from "#/algorithm";
import type { Mnemonic } from "#/mnemonic";
import type { DerivationPath } from "#/path";
import { deriveNode, eraseNode, expandKeySeed, type KeySeed } from "#/slip-0174";

/**
 * SLIP-0174: the key generation seed ξ at `path` of the mnemonic, for the algorithm. The BIP39 seed
 * and every node are zeroed before it returns. The caller erases ξ after use.
 */
export const derive = (mnemonic: Mnemonic, algorithm: Algorithm, path: DerivationPath): KeySeed => {
  const seed = mnemonicToSeedSync(mnemonic);
  try {
    const node = deriveNode(seed, algorithm, path);
    try {
      return expandKeySeed(node, algorithm);
    } finally {
      eraseNode(node);
    }
  } finally {
    seed.fill(0);
  }
};
