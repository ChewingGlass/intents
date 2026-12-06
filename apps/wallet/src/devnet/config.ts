// Where the wallet runs. A dev server forwards `/api` to a local intents service. A build for the
// hosted demo names the service and the RPC in its environment.

import { serviceClient } from "@sdp/intents-client/service";

export const CLUSTER = "devnet";

export function explorerTransaction(signature: string): string {
  return `https://explorer.solana.com/tx/${signature}?cluster=${CLUSTER}`;
}

export const SERVICE_URL: string = import.meta.env.VITE_SERVICE_URL ?? "/api";

export const PUBLIC_DEVNET = "https://api.devnet.solana.com";

export const RPC_URL: string = import.meta.env.VITE_RPC_URL ?? PUBLIC_DEVNET;

export const service = serviceClient(SERVICE_URL);

/// The registry explorer (`apps/intents-playground`) that runs against the same service.
export const REGISTRY_URL: string = import.meta.env.VITE_REGISTRY_URL ?? "http://localhost:5181";

/// Every text runs through the service's Kora relay. Kora pays the network fee, and the vault pays
/// the relay its quoted fee in the same transaction.
export const RELAY_EXECUTION = { type: "relay", relay: "local-kora" } as const;
