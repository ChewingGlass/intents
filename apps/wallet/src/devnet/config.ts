// Where the wallet runs. A dev server forwards `/api` to a local intents service. A build for the
// hosted demo names the service and the RPC in its environment.

import { serviceClient } from "@sdp/intents-client/service";

export const CLUSTER = "devnet";

export const SERVICE_URL: string = import.meta.env.VITE_SERVICE_URL ?? "/api";

export const PUBLIC_DEVNET = "https://api.devnet.solana.com";

export const RPC_URL: string = import.meta.env.VITE_RPC_URL ?? PUBLIC_DEVNET;

export const service = serviceClient(SERVICE_URL);
