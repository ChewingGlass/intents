// The page's JSON-RPC. The dev server forwards `/rpc` to the surfnet. A hosted build names a public
// RPC in `VITE_PLAYGROUND_PAGE_RPC`, which the browser calls itself.

import { fromBase64 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { rpcCall } from "@intents/client/rpc";
import type { SigningRpc } from "@intents/verifier";

export const PAGE_RPC = import.meta.env.VITE_PLAYGROUND_PAGE_RPC ?? "/rpc";

/// The page runs beside a local stack. A hosted build names its page RPC, and has no local wallet,
/// no Jupiter wrapper and no surfnet cheatcodes, so the page does not call them.
export const LOCAL_STACK = import.meta.env.VITE_PLAYGROUND_PAGE_RPC === undefined;

const primary = import.meta.env.VITE_PLAYGROUND_PAGE_RPC ?? import.meta.env.VITE_PLAYGROUND_RPC;
const secondary = import.meta.env.VITE_PLAYGROUND_REVIEW_RPC;
const proxyToLoopback =
  PAGE_RPC === "/rpc" &&
  ["localhost", "127.0.0.1", "[::1]"].includes(
    new URL(import.meta.env.VITE_PLAYGROUND_RPC).hostname
  );

export const SIGNING_RPC: SigningRpc =
  secondary === undefined ? (proxyToLoopback ? PAGE_RPC : primary) : { primary, secondary };

/// The result of one call. An error answer throws an `RpcError`.
export const pageRpc = (method: string, params: unknown[]): Promise<unknown> =>
  rpcCall(PAGE_RPC, method, params, (result) => result);

/// The account from the page's own RPC, or `null` when the account does not exist.
export async function readAccount(address: string): Promise<PageAccount | null> {
  const result = await pageRpc("getAccountInfo", [
    address,
    { encoding: "base64", commitment: "confirmed" },
  ]);
  const value = nested(result, "value");
  if (value === null) return null;

  const data = nested(value, "data");
  const encoded = Array.isArray(data) ? data[0] : undefined;
  const owner = nested(value, "owner");
  if (typeof encoded !== "string" || typeof owner !== "string")
    throw new Error("The RPC answered an account without data or an owner.");

  return { owner, data: fromBase64(encoded) };
}

/// The property at `path` of a JSON answer, or `null` when a step is missing or null.
function nested(value: unknown, ...path: string[]): unknown {
  return path.reduce<unknown>(
    (step, key) =>
      typeof step === "object" && step !== null ? (Reflect.get(step, key) ?? null) : null,
    value
  );
}
