// A transaction from the service, signed by the page's fee payer and any new account's key that the
// page made for it, then sent to devnet.

import { signedTransaction } from "@sdp/intents-client/browser-wallet";
import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import type { Plan } from "@sdp/intents-client/service";

import type { FeePayer } from "@/devnet/fee-payer";
import { confirm, sendTransaction } from "@/devnet/rpc";

export type ServiceTransaction = NonNullable<Plan["transaction"]>;

/// A key that the page made for a new account, such as a coin's mint.
export interface NewKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

/// Signs only as the fee payer and as keys that the page made for this request. The message must
/// need each of them, so the page never signs for an account it did not create.
export async function signAndSend(
  transaction: ServiceTransaction,
  payer: FeePayer,
  newKeys: NewKey[] = []
): Promise<string> {
  const message = fromBase64(transaction.messageBytes);
  const presigned = transaction.presigned.map((entry) => ({
    address: entry.address,
    signature: fromBase58(entry.signature),
  }));
  const ours = await Promise.all(
    [payer, ...newKeys].map(async (key) => ({
      address: key.address,
      signature: await key.sign(message),
    }))
  );
  const wire = signedTransaction(message, [...presigned, ...ours]);

  if (wire === null) throw new Error("the transaction needs a signer that this page does not hold");

  const signature = await sendTransaction(wire);
  await confirm(signature);

  return signature;
}
