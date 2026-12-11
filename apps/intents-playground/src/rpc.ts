// The page's JSON-RPC. The dev server forwards `/rpc` to the surfnet. A hosted build names a public
// RPC in `VITE_PLAYGROUND_PAGE_RPC`, which the browser calls itself.

import type { SigningRpc } from "@sdp/intents-verifier";

export const PAGE_RPC = import.meta.env.VITE_PLAYGROUND_PAGE_RPC ?? "/rpc";

const primary = import.meta.env.VITE_PLAYGROUND_PAGE_RPC ?? import.meta.env.VITE_PLAYGROUND_RPC;
const secondary = import.meta.env.VITE_PLAYGROUND_REVIEW_RPC;
const proxyToLoopback =
  PAGE_RPC === "/rpc" &&
  ["localhost", "127.0.0.1", "[::1]"].includes(
    new URL(import.meta.env.VITE_PLAYGROUND_RPC).hostname
  );

export const SIGNING_RPC: SigningRpc =
  secondary === undefined ? (proxyToLoopback ? PAGE_RPC : primary) : { primary, secondary };

/// The JSON answer of one call. The caller reads its `result` or its `error`.
export async function pageRpc(method: string, params: unknown[]): Promise<unknown> {
  const response = await fetch(PAGE_RPC, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });

  return response.json();
}
