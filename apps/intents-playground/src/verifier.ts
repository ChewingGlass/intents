// Verifies a plan's transaction in the browser with `@sdp/intents-verifier`. It reads the surfnet
// through the dev server's `/rpc`, so the service that planned the transaction takes no part.

import { fromBase64 } from "@sdp/intents-client/encoding";
import {
  type BunkerApproval,
  type OwnerReviewRequest,
  type VerifiedTransaction,
  Verifier,
} from "@sdp/intents-verifier";
import { SURFNET_RPC } from "@/rpc";

export interface Verified extends VerifiedTransaction {
  /// Whether the transaction proves the message that the plan shows.
  matches: boolean;
}

let loading: Promise<Verifier> | null = null;

/// The module loads on the first verify, so a page with no built module still runs.
function verifier(): Promise<Verifier> {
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

/// The bytes that `owner` signs for a private bunker, built in the module.
export async function ownerMessages(owner: string, text?: string) {
  return (await verifier()).ownerMessages(owner, text);
}

/// The bunker and the vault of `owner`, as the bunker program derives them.
export async function bunkerAddresses(owner: string) {
  return (await verifier()).bunker(owner);
}

export async function verifyPlan(bytes: Uint8Array, message: string, intents: string[]) {
  const verified = await (await verifier()).verifyMessage(
    bytes,
    SURFNET_RPC,
    intents.map(fromBase64)
  );

  return { ...verified, matches: verified.message === message } satisfies Verified;
}

export async function approveBunkerRelay(
  message: Uint8Array,
  approvals: readonly BunkerApproval[]
) {
  return (await verifier()).approveBunkerRelay(message, SURFNET_RPC, approvals);
}

export async function reviewOwnerAuthorization<T extends OwnerReviewRequest>(
  request: T,
  candidate: string
) {
  return (await verifier()).reviewOwnerAuthorization(request, candidate, SURFNET_RPC);
}
