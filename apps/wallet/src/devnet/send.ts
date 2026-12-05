// A text's transaction goes through the service's Kora relay. Kora signs as the fee payer and the
// service sends it. A key that the page made for a new account, such as a coin's mint, co-signs.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import type { Plan } from "@sdp/intents-client/service";

import { service } from "@/devnet/config";
import { DevnetError, fail } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";

export type ServiceTransaction = NonNullable<Plan["transaction"]>;

/// A key that the page made for a new account, such as a coin's mint.
export interface NewKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

/// The bunker's `StaleNonce` (6004): another text on the lane ran first.
const STALE_NONCE = "custom program error: 0x1774";

/// A service call that sends a text's transaction. A stale nonce becomes its own failure, so the
/// page asks the owner to review the new text.
export async function sending<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await serviceCall(call);
  } catch (error) {
    if (error instanceof DevnetError && error.message.includes(STALE_NONCE))
      fail({ kind: "staleNonce" });

    throw error;
  }
}

/// Signs as each key that the page made for this request, and has the relay sign as the fee payer
/// and send. The service refuses a transaction that needs any other signer. Returns the signature
/// once it lands.
export async function relayCoSigned(
  transaction: ServiceTransaction,
  newKeys: readonly NewKey[]
): Promise<string> {
  const message = fromBase64(transaction.messageBytes);
  const signatures = await Promise.all(
    newKeys.map(async (key) => ({
      address: key.address,
      signature: base58(await key.sign(message)),
    }))
  );
  const relayed = await sending(() =>
    service.relayTransaction(transaction.messageBytes, signatures)
  );

  return relayed.signature;
}
