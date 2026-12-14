// Verifies a plan's transaction in the browser with `@sdp/intents-verifier`. It reads the chain
// through the page's RPC (`@/rpc`), so the service that planned the transaction takes no part.

import {
  type SigningReviewRequest,
  type VerifiedTransaction,
  Verifier,
} from "@sdp/intents-verifier";
import { SIGNING_RPC } from "@/rpc";

export interface Verified extends VerifiedTransaction {
  /// Whether the transaction proves the message that the plan shows.
  matches: boolean;
}

let loading: Promise<Verifier> | null = null;

/// The module loads on the first verify, so a page with no built module still runs.
export function verifier(): Promise<Verifier> {
  loading ??= import("@sdp/intents-verifier/verifier.wasm?url")
    .then((module) => Verifier.load(module.default))
    .catch((error: unknown) => {
      loading = null;
      throw new Error(
        `The verifier module does not load. Build it with \`pnpm --filter @sdp/intents-verifier build:wasm\`.\n\n${error}`
      );
    });

  return loading;
}

export async function reviewTransaction(message: Uint8Array, request: SigningReviewRequest) {
  return (await verifier()).reviewTransaction(message, request, SIGNING_RPC);
}
