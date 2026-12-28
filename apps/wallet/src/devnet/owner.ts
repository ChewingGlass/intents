// The owner's wallet as the page uses it. It signs the text of a Vector account, and it may sign one
// transaction that moves its own SOL. The Ed25519 verifier checks the signature over the raw text or
// over a Solana off-chain message of it, as a Ledger signs it. The ML-DSA-44 verifier takes only the
// raw text.

import type { WalletSignature } from "@intents/client/owner-signature";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { VerifyError } from "@intents/verifier";

import { utf8 } from "@/devnet/bytes";
import type { Payer } from "@/devnet/payer";
import { vectorEnvelopeOf } from "@/devnet/verifier";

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

/// The owner with what its scheme needs. An ML-DSA-44 owner holds the public key in base64 that
/// names it in each route, and the payer that signs and lands the messages of its texts.
export type Owner =
  | (OwnerSigner & { kind: typeof OWNER_ED25519 })
  | (OwnerSigner & { kind: typeof OWNER_ML_DSA_44; publicKey: string; payer: Payer });

/// The owner's signature of a text, and the base64 envelope of the off-chain message that the wallet
/// signed around it. The envelope is `undefined` when the wallet signed the raw text.
export interface OwnerTextSignature {
  signature: Uint8Array;
  envelope: string | undefined;
}

/// The owner's signature of `text`. The wallet signed the raw text, or an Ed25519 wallet signed an
/// off-chain message of the text that names the owner. The page refuses any other bytes.
export async function signOwnerText(owner: OwnerSigner, text: string): Promise<OwnerTextSignature> {
  const signed = await owner.sign(text);
  const expected = utf8(text);
  const same =
    signed.signedMessage.length === expected.length &&
    signed.signedMessage.every((byte, index) => byte === expected[index]);
  if (same) return { signature: signed.signature, envelope: undefined };

  const refused = `${owner.wallet.name} signed something other than the message, so Bunker stopped.`;
  if (owner.kind !== OWNER_ED25519) throw new Error(refused);

  try {
    return {
      signature: signed.signature,
      envelope: await vectorEnvelopeOf(owner.address, text, signed),
    };
  } catch (error) {
    if (error instanceof VerifyError && error.code === "signedMessage")
      throw new Error(`${owner.wallet.name} signed ${error.message}, so Bunker stopped.`);

    throw error;
  }
}
