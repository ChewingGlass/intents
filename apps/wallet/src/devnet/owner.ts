// The owner's wallet as the page uses it. It signs a bunker's texts as they are, and it may sign one
// transaction that moves its own SOL. The page checks each text's signature before it continues,
// because a wallet that signs other bytes would only fail onchain.

import { verifySignature } from "@sdp/intents-client/browser-wallet";
import { base58 } from "@sdp/intents-client/encoding";
import type { OwnerReviewRequest, ReviewedAuthorization } from "@sdp/intents-verifier";

export interface Owner {
  wallet: { name: string };
  account: { address: string; publicKey: Uint8Array };
  signMessage: (message: Uint8Array) => Promise<Uint8Array>;
  /// Signs a wire transaction that only the owner signs, and returns what the wallet signed. A
  /// wallet may add instructions of its own. `null` when the wallet signs no transactions.
  signOwnTransaction: ((transaction: Uint8Array) => Promise<Uint8Array>) | null;
}

export async function signOwnerText(
  owner: Owner,
  authorization: ReviewedAuthorization<OwnerReviewRequest["kind"]>
): Promise<string> {
  const text = authorization.consume(owner.account.address);
  const message = new TextEncoder().encode(text);
  const signature = await owner.signMessage(message);

  if (!(await verifySignature(owner.account.publicKey, message, signature))) {
    throw new Error(
      `${owner.wallet.name} signed other bytes than the text, so the page does not send it`
    );
  }

  return base58(signature);
}
