import { mnemonicToSeedSync } from "@scure/bip39";

import type { Algorithm } from "#/algorithm";
import type { Mnemonic } from "#/mnemonic";
import type { DerivationPath } from "#/path";
import { deriveNode, expandKeySeed, type KeySeed } from "#/slip-0174";

/** SLIP-0174: the key generation seed ξ at `path` of the mnemonic, for the algorithm. */
export const derive = (mnemonic: Mnemonic, algorithm: Algorithm, path: DerivationPath): KeySeed =>
  expandKeySeed(deriveNode(mnemonicToSeedSync(mnemonic), algorithm, path), algorithm);
