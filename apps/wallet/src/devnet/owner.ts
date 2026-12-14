// The owner's wallet as the page uses it. It signs the text of a Vector account, and it may sign one
// transaction that moves its own SOL. The Vector verifier checks the signature over the raw text, so
// a wallet that signs other bytes, such as a Ledger's off-chain message, is refused here.

import type { WalletSignature } from "@intents/client/owner-signature";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";

import { utf8 } from "@/devnet/bytes";

/// The owner's key scheme. Each scheme has its own text verifier program.
export const OWNER_ED25519 = 0;

const OWNER_KINDS = [OWNER_ED25519, OWNER_ML_DSA_44] as const;

export type OwnerKind = (typeof OWNER_KINDS)[number];

export const OWNER_KIND_NAMES: Record<OwnerKind, string> = {
  [OWNER_ED25519]: "Ed25519",
  [OWNER_ML_DSA_44]: "ML-DSA-44",
};

export function ownerKind(byte: unknown): OwnerKind | null {
  return OWNER_KINDS.find((kind) => kind === byte) ?? null;
}

export interface OwnerSigner {
  wallet: { name: string };
  kind: OwnerKind;
  /// The key's bytes: the 32-byte Ed25519 key, or the SHA-256 hash of an ML-DSA-44 key.
  identity: Uint8Array;
  /// `identity` in base58, which names the owner on chain.
  address: string;
  /// The wallet's signature of `text` with the key of `kind`, and the bytes that it signed.
  sign: (text: string) => Promise<WalletSignature>;
  /// Signs a wire transaction and returns what the wallet signed. A wallet may add instructions of
  /// its own. `null` when the wallet signs no transactions.
  signOwnTransaction: ((transaction: Uint8Array) => Promise<Uint8Array>) | null;
}

/// The owner's signature of `text`, which must cover exactly the bytes of `text`.
export async function signOwnerText(owner: OwnerSigner, text: string): Promise<Uint8Array> {
  const { signature, signedMessage } = await owner.sign(text);
  const expected = utf8(text);
  const same =
    signedMessage.length === expected.length &&
    signedMessage.every((byte, index) => byte === expected[index]);
  if (!same)
    throw new Error(`${owner.wallet.name} signed bytes other than the text, so the page stops.`);

  return signature;
}
