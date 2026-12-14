// Where the wallet runs. A dev server forwards `/api` to a local intents service. A build for the
// hosted demo names the service and the RPC in its environment.

import { serviceClient } from "@sdp/intents-client/service";
import type { SigningRpc } from "@sdp/intents-verifier";

import type { FailedTransaction } from "@/devnet/errors";
import type { SignerOriginOf } from "@/devnet/signer-origin";

export const CLUSTER = "devnet";

/// Before mainnet, signing moves to a separate signer origin. The type of a mainnet `CLUSTER`
/// refuses this value.
export const SIGNER_ORIGIN: SignerOriginOf<typeof CLUSTER> = { kind: "walletOrigin" };

const EXPLORER = "https://explorer.solana.com";

function explorerUrl(path: string, query: Record<string, string> = {}): string {
  return `${EXPLORER}${path}?${new URLSearchParams({ cluster: CLUSTER, ...query })}`;
}

export function explorerTransaction(signature: string): string {
  return explorerUrl(`/tx/${signature}`);
}

/// Explorer's inspector, which decodes the base64 message and simulates it. It reads legacy, v0
/// and v1 messages.
export function explorerInspector(message: string): string {
  return explorerUrl("/tx/inspector", { message });
}

export interface ExplorerLink {
  label: string;
  href: string;
}

/// The inspector of the message that failed, and the transaction once it landed.
export function explorerLinks(failed: FailedTransaction | null): ExplorerLink[] {
  const inspector =
    failed?.message == null
      ? []
      : [{ label: "Simulate it in Explorer", href: explorerInspector(failed.message) }];
  const landed =
    failed?.signature == null
      ? []
      : [
          {
            label: "Open the transaction in Explorer",
            href: explorerTransaction(failed.signature),
          },
        ];

  return [...inspector, ...landed];
}

export const SERVICE_URL: string = import.meta.env.VITE_SERVICE_URL ?? "/api";

export const PUBLIC_DEVNET = "https://api.devnet.solana.com";

export const RPC_URL: string = import.meta.env.VITE_RPC_URL ?? PUBLIC_DEVNET;

/// The RPC that reviews a text before the owner signs. The review refuses one HTTPS host, so the
/// page needs `VITE_REVIEW_RPC`, an independent host, beside `RPC_URL`. A loopback RPC needs none.
const REVIEW_RPC: string | undefined = import.meta.env.VITE_REVIEW_RPC;
export const SIGNING_RPC: SigningRpc =
  REVIEW_RPC === undefined ? RPC_URL : { primary: RPC_URL, secondary: REVIEW_RPC };

export const service = serviceClient(SERVICE_URL);

/// The registry explorer (`apps/intents-playground`) that runs against the same service.
export const REGISTRY_URL: string = import.meta.env.VITE_REGISTRY_URL ?? "http://localhost:5181";

/// Every text runs through the service's Kora relay. Kora pays the network fee, and the vault pays
/// the relay its quoted fee in the same transaction.
export const RELAY_EXECUTION = { type: "relay", relay: "local-kora" } as const;
