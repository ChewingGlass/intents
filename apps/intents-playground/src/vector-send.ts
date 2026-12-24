// Sends a signed transaction through the page's RPC and waits until the cluster confirms it.

import { confirmation, sendTransaction } from "@intents/client/rpc";
import { PAGE_RPC } from "@/rpc";

const ATTEMPTS = 40;
const POLL_MS = 400;

export async function sendAndConfirm(transaction: Uint8Array): Promise<string> {
  const signature = await sendTransaction(PAGE_RPC, transaction);
  const outcome = await confirmation(PAGE_RPC, signature, { attempts: ATTEMPTS, pollMs: POLL_MS });

  switch (outcome.kind) {
    case "confirmed":
      return signature;
    case "failed":
      throw new Error("The Vector transaction failed.");
    case "timeout":
      throw new Error("The RPC did not confirm the transaction.");
    default:
      return outcome satisfies never;
  }
}
