// A JSON-RPC call over HTTP. The caller decodes the result, so a value of another shape fails here
// and never reaches the caller as a guess. A rate-limited call retries with a growing delay.

import { toBase64 } from "#/encoding";

const BACKOFF_MS = 400;

export class RpcError extends Error {
  readonly kind: "rpc" | "rateLimited";
  readonly method: string;
  readonly reason: string;

  constructor(kind: "rpc" | "rateLimited", method: string, reason: string) {
    super(`${method}: ${reason}`);
    this.kind = kind;
    this.method = method;
    this.reason = reason;
  }
}

export interface RpcOptions {
  /// How many times a rate-limited call runs again. Without it the first limit fails the call.
  retries?: number;
  /// How long one request may take. Without it the request waits for the node.
  timeoutMs?: number;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;

const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/// One request: `null` when the node limited it, or the result.
async function once(
  url: string,
  method: string,
  params: unknown[],
  timeoutMs: number | undefined
): Promise<{ result: unknown } | null> {
  const response = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    ...(timeoutMs === undefined ? {} : { signal: AbortSignal.timeout(timeoutMs) }),
  });
  if (response.status === 429) return null;

  const answer: unknown = await response.json().catch(() => null);
  if (!isRecord(answer)) throw new RpcError("rpc", method, `HTTP ${response.status}`);

  const { error } = answer;
  if (isRecord(error)) {
    if (error.code === 429) return null;

    throw new RpcError("rpc", method, String(error.message ?? `HTTP ${response.status}`));
  }

  if (!("result" in answer)) throw new RpcError("rpc", method, `HTTP ${response.status}`);

  return { result: answer.result };
}

/// Calls `method` at `url` and returns what `decode` makes of the result. `decode` throws on a
/// result of another shape.
export async function rpcCall<T>(
  url: string,
  method: string,
  params: unknown[],
  decode: (result: unknown) => T,
  options: RpcOptions = {}
): Promise<T> {
  const retries = options.retries ?? 0;
  for (let attempt = 0; attempt <= retries; attempt++) {
    const answer = await once(url, method, params, options.timeoutMs);
    if (answer !== null) return decodeResult(method, answer.result, decode);

    await delay(BACKOFF_MS * 2 ** attempt);
  }

  throw new RpcError("rateLimited", method, "the node limited the request");
}

function decodeResult<T>(method: string, result: unknown, decode: (result: unknown) => T): T {
  try {
    return decode(result);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);

    throw new RpcError("rpc", method, `unexpected answer: ${reason}`);
  }
}

function asString(result: unknown): string {
  if (typeof result !== "string") throw new Error("expected a string");

  return result;
}

/// Sends a signed wire transaction and returns its signature.
export function sendTransaction(
  url: string,
  wire: Uint8Array,
  options?: RpcOptions
): Promise<string> {
  return rpcCall(
    url,
    "sendTransaction",
    [toBase64(wire), { encoding: "base64", preflightCommitment: "confirmed" }],
    asString,
    options
  );
}

/// How a signature ended: the cluster confirmed it, it landed with `error`, or it did not confirm
/// within the attempts.
export type Confirmation =
  | { kind: "confirmed" }
  | { kind: "failed"; error: unknown }
  | { kind: "timeout" };

export interface ConfirmationPolling extends RpcOptions {
  attempts: number;
  pollMs: number;
}

function firstStatus(result: unknown): Record<string, unknown> | null {
  const statuses = isRecord(result) ? result.value : null;
  const status = Array.isArray(statuses) ? statuses[0] : null;
  if (status === null || status === undefined) return null;
  if (!isRecord(status)) throw new Error("expected a status");

  return status;
}

/// Polls until the cluster confirms `signature`, the transaction fails, or the attempts end.
export async function confirmation(
  url: string,
  signature: string,
  polling: ConfirmationPolling
): Promise<Confirmation> {
  for (let attempt = 0; attempt < polling.attempts; attempt++) {
    const status = await rpcCall(
      url,
      "getSignatureStatuses",
      [[signature], { searchTransactionHistory: true }],
      firstStatus,
      polling
    );
    if (status !== null && status.err !== null && status.err !== undefined)
      return { kind: "failed", error: status.err };

    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized")
      return { kind: "confirmed" };

    await delay(polling.pollMs);
  }

  return { kind: "timeout" };
}
