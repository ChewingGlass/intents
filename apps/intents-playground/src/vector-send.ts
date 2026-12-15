// Sends a signed transaction through the page's RPC and waits until the cluster confirms it.

import { toBase64 } from "@intents/client/encoding";
import { pageRpc } from "@/rpc";

const ATTEMPTS = 40;
const POLL_MS = 400;

export async function sendAndConfirm(transaction: Uint8Array): Promise<string> {
  const answer = await pageRpc("sendTransaction", [
    toBase64(transaction),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);
  const signature: unknown = Reflect.get(Object(answer), "result");
  if (typeof signature !== "string") throw new Error("The RPC refused the transaction.");

  for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
    const reply = await pageRpc("getSignatureStatuses", [
      [signature],
      { searchTransactionHistory: true },
    ]);
    const statuses: unknown = Reflect.get(Object(Reflect.get(Object(reply), "result")), "value");
    const status: unknown = Array.isArray(statuses) ? statuses[0] : null;
    if (typeof status === "object" && status !== null) {
      if (Reflect.get(status, "err") !== null) throw new Error("The Vector transaction failed.");
      const confirmation: unknown = Reflect.get(status, "confirmationStatus");
      if (confirmation === "confirmed" || confirmation === "finalized") return signature;
    }

    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }

  throw new Error("The RPC did not confirm the transaction.");
}
