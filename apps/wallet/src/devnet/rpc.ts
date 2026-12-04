// Devnet's JSON-RPC: the reads the wallet shows, the faucet, and the send.

import { toBase64 } from "@sdp/intents-client/encoding";

import { RPC_URL } from "@/devnet/config";

export class RpcError extends Error {}

const RETRIES = 6;
const BACKOFF_MS = 400;

/// Public devnet answers 429 when a page polls quickly, so a rate-limited call waits and retries.
export async function rpc<T>(method: string, params: unknown[]): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    const response = await fetch(RPC_URL, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    });
    const limited = response.status === 429;
    const body = limited
      ? null
      : ((await response.json()) as { result?: T; error?: { code: number; message: string } });

    if ((limited || body?.error?.code === 429) && attempt < RETRIES) {
      await new Promise((resolve) => setTimeout(resolve, BACKOFF_MS * 2 ** attempt));
      continue;
    }

    if (body === null) throw new RpcError(`${method}: devnet limited the page's requests`);
    if (body.error !== undefined) throw new RpcError(`${method}: ${body.error.message}`);
    if (!("result" in body)) throw new RpcError(`${method}: the RPC answered with no result`);

    return body.result as T;
  }
}

export const LAMPORTS_PER_SOL = 1_000_000_000;

export async function lamports(address: string): Promise<number> {
  return (await rpc<{ value: number }>("getBalance", [address, { commitment: "confirmed" }])).value;
}

export async function sendTransaction(wire: Uint8Array): Promise<string> {
  return rpc<string>("sendTransaction", [
    toBase64(wire),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);
}

const CONFIRM_POLL_MS = 1500;
const CONFIRM_ATTEMPTS = 40;

/// Waits until `signature` is confirmed, and throws the transaction's error when it failed.
export async function confirm(signature: string): Promise<void> {
  for (let attempt = 0; attempt < CONFIRM_ATTEMPTS; attempt++) {
    const statuses = await rpc<{
      value: ({ confirmationStatus: string | null; err: unknown } | null)[];
    }>("getSignatureStatuses", [[signature]]);
    const status = statuses.value[0];

    if (status?.err) throw new RpcError(`the transaction failed: ${JSON.stringify(status.err)}`);
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized") {
      return;
    }

    await new Promise((resolve) => setTimeout(resolve, CONFIRM_POLL_MS));
  }

  throw new RpcError(`${signature} did not confirm`);
}
