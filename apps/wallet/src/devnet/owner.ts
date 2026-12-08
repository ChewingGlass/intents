// The owner's wallet as the page uses it. It signs a bunker's texts, and it may sign one transaction
// that moves its own SOL. The page checks each text's signature before it continues, because a
// wallet that signs other bytes would only fail onchain.

import type { WalletSignature } from "@sdp/intents-client/owner-signature";
import type { SignedText } from "@sdp/intents-client/service";
import type { OwnerReviewRequest, ReviewedAuthorization } from "@sdp/intents-verifier";

import { checkOwnerSignature } from "@/devnet/verifier";

export interface Owner {
  wallet: { name: string };
  account: { address: string; publicKey: Uint8Array };
  signMessage: (message: Uint8Array) => Promise<WalletSignature>;
  /// Signs a wire transaction that only the owner signs, and returns what the wallet signed. A
  /// wallet may add instructions of its own. `null` when the wallet signs no transactions.
  signOwnTransaction: ((transaction: Uint8Array) => Promise<Uint8Array>) | null;
}

/// The owner's signature of the reviewed text. A wallet that signs for a Ledger signs an off-chain
/// message of the text, and the request then carries its header.
export async function signOwnerText(
  owner: Owner,
  authorization: ReviewedAuthorization<OwnerReviewRequest["kind"]>
): Promise<SignedText> {
  const text = authorization.consume(owner.account.address);
  const signed = await owner.signMessage(new TextEncoder().encode(text));

  return checkOwnerSignature(owner, text, signed);
}
