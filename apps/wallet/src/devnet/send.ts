// A text's transaction goes through the service's Kora relay. Kora signs as the fee payer and the
// service sends it. A key that the page made for a new account, such as a coin's mint, co-signs.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import type { Plan } from "@sdp/intents-client/service";
import type { NewKey } from "@sdp/intents-command/fill/service";
import type { BunkerApproval } from "@sdp/intents-verifier";

import { service } from "@/devnet/config";
import { DevnetError, fail, sendingMessage } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";
import { approveBunkerRelay } from "@/devnet/verifier";

export type ServiceTransaction = NonNullable<Plan["transaction"]>;

/// The bunker's `StaleNonce` (6004): another text on the lane ran first.
const STALE_NONCE = "custom program error: 0x1774";

/// A service call that sends a text's transaction. A stale nonce becomes its own failure, so the
/// page asks the owner to review the new text.
export async function sending<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await serviceCall(call);
  } catch (error) {
    if (error instanceof DevnetError && error.message.includes(STALE_NONCE))
      fail({ kind: "staleNonce" }, error.transactionMessage);

    throw error;
  }
}

/// Signs as each key that the page made for this request, and has the relay sign as the fee payer
/// and send. The signature is a submission receipt until the wallet verifies it onchain.
/// `signatureBuffer` writes the owner's signature for an execute that does not fit one transaction
/// with it. The relay lands it first and waits for it, then sends the execute.
export async function relayCoSigned(
  transaction: ServiceTransaction,
  signatureBuffer: ServiceTransaction | null,
  approval: BunkerApproval,
  newKeys: readonly NewKey[]
): Promise<{ signature: string; message: Uint8Array }> {
  const approved = await approveBunkerRelay(fromBase64(transaction.messageBytes), approval);
  if (
    approved === null ||
    approved.coSigners.length !== newKeys.length ||
    new Set(newKeys.map((key) => key.address)).size !== newKeys.length ||
    !newKeys.every((key) => approved.coSigners.includes(key.address))
  ) {
    return fail({
      kind: "wallet",
      reason: "The relay requires different keys than this command created.",
    });
  }

  const signatures = await Promise.all(
    newKeys.map(async (key) => ({
      address: key.address,
      signature: base58(await key.sign(approved)),
    }))
  );
  const relayed = await sendingMessage(transaction.messageBytes, () =>
    sending(() =>
      service.relayTransaction(
        transaction.messageBytes,
        signatures,
        signatureBuffer?.messageBytes ?? null
      )
    )
  );

  return { signature: relayed.signature, message: approved.message() };
}
