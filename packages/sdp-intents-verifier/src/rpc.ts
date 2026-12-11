import { VerifyError } from "#/error";
import { parseRpcResponse } from "#/responses";
import type { Account } from "#/types";

const MAX_ACCOUNTS_PER_FETCH = 100;
const RPC_TIMEOUT_MS = 15_000;

type JsonReviver = (key: string, value: unknown, context?: { source: string }) => unknown;
const parseJson: (text: string, reviver: JsonReviver) => unknown = JSON.parse;

/// Reads at the caller's commitment.
export async function getMultipleAccounts(
  rpc: string,
  addresses: string[],
  commitment: "processed" | "confirmed" = "processed"
): Promise<(Account | null)[]> {
  const chunks = Array.from(
    { length: Math.ceil(addresses.length / MAX_ACCOUNTS_PER_FETCH) },
    (_, index) =>
      addresses.slice(index * MAX_ACCOUNTS_PER_FETCH, (index + 1) * MAX_ACCOUNTS_PER_FETCH)
  );
  const answers = await Promise.all(chunks.map((chunk) => fetchChunk(rpc, chunk, commitment)));

  return answers.flat();
}

async function fetchChunk(
  rpc: string,
  addresses: string[],
  commitment: "processed" | "confirmed"
): Promise<(Account | null)[]> {
  const response = await requestRpc(rpc, "getMultipleAccounts", [
    addresses,
    { encoding: "base64", commitment },
  ]);
  const body = parseRpcResponse(parseJson(await response.text(), readLamports), response.status);

  if (body.kind === "error") {
    throw new VerifyError("rpc", `getMultipleAccounts failed: ${body.message}`);
  }

  if (body.accounts.length !== addresses.length) {
    throw new VerifyError("rpc", `getMultipleAccounts failed: ${response.status}`);
  }

  return body.accounts.map((account) =>
    account === null
      ? null
      : {
          owner: account.owner,
          lamports: BigInt(account.lamports),
          data: Uint8Array.from(atob(account.data[0]), (character) => character.charCodeAt(0)),
        }
  );
}

function readLamports(key: string, value: unknown, context?: { source: string }): unknown {
  // The parsed number can lose bits before the verifier compares balances.
  if (
    key === "lamports" &&
    typeof value === "number" &&
    !Number.isSafeInteger(value) &&
    context !== undefined &&
    /^\d{1,20}$/.test(context.source)
  ) {
    return BigInt(context.source);
  }

  return value;
}

export async function requestRpc(
  rpc: string,
  method: "getMultipleAccounts" | "getGenesisHash",
  params: unknown[]
): Promise<Response> {
  const response = await fetch(rpc, {
    method: "POST",
    redirect: "error",
    signal: AbortSignal.timeout(RPC_TIMEOUT_MS),
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });

  if (!response.ok) {
    throw new VerifyError("rpc", `${method} failed: HTTP ${response.status}`);
  }

  return response;
}
