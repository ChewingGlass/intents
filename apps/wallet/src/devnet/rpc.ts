// Devnet's JSON-RPC. Each call decodes its answer with a schema, so a value of another shape fails
// and never reaches the page as a guess. A rate-limited call retries with a growing delay.

import { fromBase64 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { confirmation, RpcError, rpcCall, sendTransaction as sendRaw } from "@intents/client/rpc";
import { z } from "zod";

import { RPC_URL } from "@/devnet/config";
import { DevnetError, fail, UNKNOWN_BLOCKHASH } from "@/devnet/errors";

const RETRIES = 6;
const CONFIRM_POLL_MS = 1500;
const CONFIRM_ATTEMPTS = 40;

export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(timer);
      reject(signal.reason);
    });
  });
}

const OPTIONS = { retries: RETRIES };

/// Runs `call`, which fails with an `RpcError`, and turns that failure into a devnet failure.
async function failing<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (!(error instanceof RpcError)) throw error;

    return fail(
      error.kind === "rateLimited"
        ? { kind: "rateLimited", method: error.method }
        : { kind: "rpc", method: error.method, reason: error.reason }
    );
  }
}

export function rpc<T>(method: string, params: unknown[], result: z.ZodType<T>): Promise<T> {
  return failing(() => rpcCall(RPC_URL, method, params, (value) => result.parse(value), OPTIONS));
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
    return await failing(() => sendRaw(RPC_URL, wire, OPTIONS));
  } catch (error) {
    const unknownBlockhash =
      error instanceof DevnetError &&
      error.failure.kind === "rpc" &&
      UNKNOWN_BLOCKHASH.test(error.failure.reason);
    if (unknownBlockhash) return fail({ kind: "blockhashNotFound" });

    throw error;
  }
}

/// Waits until `signature` is confirmed. A transaction that landed with an error fails.
export async function confirm(signature: string): Promise<void> {
  const outcome = await failing(() =>
    confirmation(RPC_URL, signature, {
      attempts: CONFIRM_ATTEMPTS,
      pollMs: CONFIRM_POLL_MS,
      ...OPTIONS,
    })
  );
  if (outcome.kind === "confirmed") return;

  fail({
    kind: "transaction",
    signature,
    reason:
      outcome.kind === "failed" ? JSON.stringify(outcome.error) : "it did not confirm in time",
  });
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
