// A transaction from the service, signed by the page's fee payer and any new account's key that the
// page made for it, then sent to devnet.

import { signedTransaction } from "@sdp/intents-client/browser-wallet";
import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import type { Plan } from "@sdp/intents-client/service";

import { DevnetError, fail } from "@/devnet/errors";
import type { FeePayer } from "@/devnet/fee-payer";
import { confirm, sendTransaction, sleep } from "@/devnet/rpc";

export type ServiceTransaction = NonNullable<Plan["transaction"]>;

/// A key that the page made for a new account, such as a coin's mint.
export interface NewKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

/// Signs only as the fee payer and as keys that the page made for this request, then sends and
/// confirms. A transaction that needs another signer is not sent.
export async function signAndSend(
  transaction: ServiceTransaction,
  payer: FeePayer,
  newKeys: readonly NewKey[] = []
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
  if (wire === null)
    fail({ kind: "wallet", reason: "the transaction needs a signer that this page does not hold" });

  const signature = await sendUntilValid(wire);
  await confirm(signature);

  return signature;
}

/// The bunker's `InvalidWindow` (6003), which a node a few slots behind the service's returns for a
/// text whose start it has not reached yet.
const NOT_YET_VALID = "custom program error: 0x1773";
const NOT_YET_VALID_RETRIES = 5;
const NOT_YET_VALID_WAIT_MS = 2000;

/// Public devnet balances requests across nodes at different slots. A signed text stays valid until
/// it expires, so the page sends it again while a lagging node has not reached its start.
async function sendUntilValid(wire: Uint8Array): Promise<string> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await sendTransaction(wire);
    } catch (error) {
      const early = error instanceof DevnetError && error.message.includes(NOT_YET_VALID);
      if (!early || attempt === NOT_YET_VALID_RETRIES) throw error;

      await sleep(NOT_YET_VALID_WAIT_MS);
    }
  }
}
