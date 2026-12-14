// `@sdp/intents-verifier` in the browser. The page derives addresses and reads registry documents
// with the module's code, so a service cannot have the wallet show another account as the owner's.

import type {
  ApprovedRelayTransaction,
  IntentAmountsRequest,
  ReviewedVectorText,
  VectorApproval,
  VectorTextReviewRequest,
} from "@sdp/intents-verifier";
import { Verifier } from "@sdp/intents-verifier";
import { RPC_URL, SIGNING_RPC } from "@/devnet/config";

let loading: Promise<Verifier> | null = null;

function verifier(): Promise<Verifier> {
  loading ??= import("@sdp/intents-verifier/verifier.wasm?url")
    .then((module) => Verifier.load(module.default))
    .catch((error: unknown) => {
      loading = null;
      throw error;
    });

  return loading;
}

/// The program address of `seeds` under `program`, derived in the page.
export async function programAddress(
  program: string,
  seeds: readonly Uint8Array[]
): Promise<string> {
  return (await verifier()).programAddress(program, seeds);
}

export async function readRegistryInterfaces(
  references: readonly string[],
  organizations: readonly string[]
): Promise<Record<string, unknown>[]> {
  return (await verifier()).registryInterfaces(references, organizations, RPC_URL);
}

export async function resolveIntentAmounts(intent: IntentAmountsRequest, payer: string) {
  return (await verifier()).resolveIntentAmounts(intent, payer, RPC_URL);
}

/// The service's text, reviewed in the page against the plan that the page sent. A refusal throws a
/// `VerifyError`.
export async function reviewVectorText(
  request: VectorTextReviewRequest
): Promise<ReviewedVectorText> {
  return (await verifier()).reviewVectorText(request, SIGNING_RPC);
}

/// The submitted `message`, approved only when it is the reviewed transaction with the owner's
/// signature. A generated key signs only the answer.
export async function approveVectorRelay(
  message: Uint8Array,
  approval: VectorApproval
): Promise<ApprovedRelayTransaction> {
  return (await verifier()).approveVectorRelay(message, RPC_URL, approval);
}
