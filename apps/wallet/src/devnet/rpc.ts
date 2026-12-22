// Devnet's JSON-RPC. Each call decodes its answer with a schema, so a value of another shape fails
// and never reaches the page as a guess. A rate-limited call retries with a growing delay.

import { fromBase64, toBase64 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { z } from "zod";

import { RPC_URL } from "@/devnet/config";
import { DevnetError, fail, UNKNOWN_BLOCKHASH } from "@/devnet/errors";

const RETRIES = 6;
const BACKOFF_MS = 400;
const CONFIRM_POLL_MS = 1500;
const CONFIRM_ATTEMPTS = 40;

const RpcAnswer = z.union([
  z.object({ error: z.object({ code: z.number(), message: z.string() }) }),
  z.object({ result: z.unknown() }),
]);

export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(timer);
      reject(signal.reason);
    });
  });
}

/// One request: `null` when devnet limited it, or the decoded result.
async function once<T>(
  method: string,
  params: unknown[],
  result: z.ZodType<T>
): Promise<{ value: T } | null> {
  const response = await fetch(RPC_URL, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
  if (response.status === 429) return null;

  const answer = RpcAnswer.safeParse(await response.json());
  if (!answer.success) return fail({ kind: "rpc", method, reason: `HTTP ${response.status}` });
  if ("error" in answer.data) {
    if (answer.data.error.code === 429) return null;
    return fail({ kind: "rpc", method, reason: answer.data.error.message });
  }

  const decoded = result.safeParse(answer.data.result);
  if (!decoded.success)
    return fail({ kind: "rpc", method, reason: `unexpected answer: ${decoded.error.message}` });

  return { value: decoded.data };
}

export async function rpc<T>(method: string, params: unknown[], result: z.ZodType<T>): Promise<T> {
  for (let attempt = 0; attempt <= RETRIES; attempt++) {
    const answer = await once(method, params, result);
    if (answer !== null) return answer.value;

    await sleep(BACKOFF_MS * 2 ** attempt);
  }

  return fail({ kind: "rateLimited", method });
}

export const LAMPORTS_PER_SOL = 1_000_000_000;

/// The lamports that keep an account of `bytes` bytes rent-exempt.
export async function rentExemption(bytes: number): Promise<bigint> {
  // biome-ignore lint/security/noSecrets: an RPC method name.
  return BigInt(await rpc("getMinimumBalanceForRentExemption", [bytes], z.number()));
}

export async function lamports(address: string): Promise<number> {
  return (
    await rpc("getBalance", [address, { commitment: "confirmed" }], z.object({ value: z.number() }))
  ).value;
}

/// Account data as `[base64, "base64"]`.
export const Base64Data = z.tuple([z.string(), z.string()]);

/// The base64 data of an account, or `null` when it does not exist.
export const AccountData = z.nullable(
  z.object({ owner: z.string(), lamports: z.number(), data: Base64Data })
);

export type RawAccount = NonNullable<z.infer<typeof AccountData>>;

export function accountInfo(
  address: string,
  context?: { commitment: "finalized"; minContextSlot: number }
): Promise<RawAccount | null> {
  return rpc(
    "getAccountInfo",
    [address, { encoding: "base64", commitment: "confirmed", ...context }],
    z.object({ value: AccountData })
  ).then(({ value }) => value);
}

/// The account in the form that the reviews of `@intents/client` read.
export async function readAccount(address: string): Promise<PageAccount | null> {
  const account = await accountInfo(address);

  return account === null ? null : { owner: account.owner, data: fromBase64(account.data[0]) };
}

/// Each account in the order of `addresses`, with `null` for one that does not exist.
export async function multipleAccounts(addresses: string[]): Promise<(RawAccount | null)[]> {
  const { value } = await rpc(
    "getMultipleAccounts",
    [addresses, { encoding: "base64", commitment: "confirmed" }],
    z.object({ value: z.array(AccountData) })
  );

  return value;
}

export async function latestBlockhash(): Promise<string> {
  const { value } = await rpc(
    "getLatestBlockhash",
    [{ commitment: "confirmed" }],
    z.object({ value: z.object({ blockhash: z.string() }) })
  );

  return value.blockhash;
}

export async function currentEpoch(): Promise<bigint> {
  const { epoch } = await rpc(
    "getEpochInfo",
    [{ commitment: "confirmed" }],
    z.object({ epoch: z.number().int().nonnegative() })
  );

  return BigInt(epoch);
}

/// Sends a signed transaction. A node that does not know its blockhash fails with
/// `blockhashNotFound`, so a caller can give the message a new blockhash.
export async function sendTransaction(wire: Uint8Array): Promise<string> {
  try {
    return await rpc(
      "sendTransaction",
      [toBase64(wire), { encoding: "base64", preflightCommitment: "confirmed" }],
      z.string()
    );
  } catch (error) {
    const unknownBlockhash =
      error instanceof DevnetError &&
      error.failure.kind === "rpc" &&
      UNKNOWN_BLOCKHASH.test(error.failure.reason);
    if (unknownBlockhash) return fail({ kind: "blockhashNotFound" });

    throw error;
  }
}

const Status = z.object({
  value: z.tuple([
    z.nullable(z.object({ confirmationStatus: z.nullable(z.string()), err: z.unknown() })),
  ]),
});

/// Waits until `signature` is confirmed. A transaction that landed with an error fails.
export async function confirm(signature: string): Promise<void> {
  for (let attempt = 0; attempt < CONFIRM_ATTEMPTS; attempt++) {
    const [found] = (await rpc("getSignatureStatuses", [[signature]], Status)).value;
    if (found?.err) fail({ kind: "transaction", signature, reason: JSON.stringify(found.err) });
    if (found?.confirmationStatus === "confirmed" || found?.confirmationStatus === "finalized")
      return;

    await sleep(CONFIRM_POLL_MS);
  }

  fail({ kind: "transaction", signature, reason: "it did not confirm in time" });
}

export async function landedTransaction<T>(
  signature: string,
  encoding: "base64" | "json",
  commitment: "confirmed" | "finalized",
  schema: z.ZodType<T>
): Promise<T> {
  const shape = z.nullable(schema);
  for (let attempt = 0; attempt < CONFIRM_ATTEMPTS; attempt++) {
    const landed = await rpc(
      "getTransaction",
      [signature, { encoding, commitment, maxSupportedTransactionVersion: 1 }],
      shape
    );
    if (landed !== null) return landed;

    await sleep(CONFIRM_POLL_MS);
  }

  return fail({ kind: "transaction", signature, reason: "it did not confirm in time" });
}
