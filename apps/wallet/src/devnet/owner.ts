// The owner's wallet as the page uses it. It signs a bunker's texts, and it may sign one transaction
// that moves its own SOL. The page checks each text's signature before it continues, because a
// wallet that signs other bytes would only fail onchain.

import { OWNER_ED25519, type WalletSignature } from "@sdp/intents-client/owner-signature";
import type { SignedOpen, SignedText } from "@sdp/intents-client/service";
import type { OwnerReviewRequest, ReviewedAuthorization } from "@sdp/intents-verifier";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { checkOwnerSignature } from "@/devnet/verifier";

const OWNER_KINDS = [OWNER_ED25519, OWNER_ML_DSA_44] as const;

/// An `owner_kind` byte of `BunkerV1` that the page knows.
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
  /// The 32 bytes in `BunkerV1.owner`: the Ed25519 key, or the SHA-256 hash of an ML-DSA-44 key.
  identity: Uint8Array;
  /// `identity` in base58, which names the owner on chain.
  address: string;
  /// The wallet's signature of `text` with the key of `kind`, and the bytes that it signed.
  sign: (text: string) => Promise<WalletSignature>;
  /// Signs a wire transaction that only the owner signs, and returns what the wallet signed. A
  /// wallet may add instructions of its own. `null` when the wallet signs no transactions.
  signOwnTransaction: ((transaction: Uint8Array) => Promise<Uint8Array>) | null;
}

/// The owner's signature of the reviewed text. A wallet that signs for a Ledger signs an off-chain
/// message of the text, and the request then carries its header.
export async function signOwnerText(
  owner: OwnerSigner,
  authorization: ReviewedAuthorization<OwnerReviewRequest["kind"]>,
  bunker: string
): Promise<SignedText> {
  const { signature, signedForm } = await signOwnerTextOfKind(owner, authorization, bunker);

  return { signature, signedForm };
}

/// `signOwnerText`, with the kind that the chain records for the owner, which an open names. An open
/// passes `bunker` as `null`, because the bunker does not exist yet.
export async function signOwnerTextOfKind(
  owner: OwnerSigner,
  authorization: ReviewedAuthorization<OwnerReviewRequest["kind"]>,
  bunker: string | null
): Promise<SignedOpen> {
  const text = authorization.consume(owner.address);
  const signed = await owner.sign(text);

  return checkOwnerSignature(owner, text, signed, bunker);
}
