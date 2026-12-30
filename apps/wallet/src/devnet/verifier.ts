// `@intents/verifier` in the browser. The page derives addresses and reads registry documents
// with the module's code, so a service cannot have the wallet show another account as the owner's.

import { vectorEnvelope, type WalletSignature } from "@intents/client/owner-signature";
import {
  type ReviewedCancel,
  reviewVectorCancel as reviewCancel,
  type VectorCancelRequest,
} from "@intents/client/vector-cancel-review";
import {
  type ConfirmedWallet,
  confirmedWallets as confirmWallets,
} from "@intents/client/vector-confirmed-wallet";
import {
  type CreateOwner,
  DEVNET_VECTOR_PROGRAMS,
  type ExpectedInstruction,
  type ReviewedVectorCreate,
  reviewVectorCreate as reviewCreate,
  type VectorCreateRequest,
} from "@intents/client/vector-create-review";
import { type FollowSetupRequest, followSetup } from "@intents/client/vector-follow-setup";
import {
  type ReviewedScopeSetup,
  reviewScopeSetup as reviewSetup,
  type ScopeSetupRequest,
} from "@intents/client/vector-setup-review";
import {
  signatureBufferOf as bufferOf,
  reviewSignatureBuffer as reviewBuffer,
  type SignatureBufferRequest,
} from "@intents/client/vector-signature-buffer-review";
import type {
  ApprovedRelayTransaction,
  GuardStep,
  GuardStepsRequest,
  IntentAmountsRequest,
  ReviewedVectorText,
  StatedAction,
  VectorApproval,
  VectorTextReviewRequest,
} from "@intents/verifier";
import { Verifier } from "@intents/verifier";
import { RPC_URL, SIGNING_RPC } from "@/devnet/config";
import { readAccount } from "@/devnet/rpc";

let loading: Promise<Verifier> | null = null;

function verifier(): Promise<Verifier> {
  loading ??= import("@intents/verifier/verifier.wasm?url")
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

/// The wallets among the service's `claims` that the owner's key controls, confirmed in the page.
export async function confirmedWallets(
  owner: CreateOwner,
  claims: Parameters<typeof confirmWallets>[2]
): Promise<ConfirmedWallet[]> {
  const chain = { verifier: await verifier(), readAccount, cluster: "devnet" };

  return confirmWallets(chain, owner, claims);
}

/// The service's create transactions, reviewed in the page against the ones that the page builds
/// itself. A refusal throws a `VectorCreateRefused`.
export async function reviewVectorCreate(
  request: Omit<VectorCreateRequest, "programs">
): Promise<ReviewedVectorCreate> {
  return reviewCreate(await verifier(), { ...request, programs: DEVNET_VECTOR_PROGRAMS });
}

/// The service's cancel transaction, read in the page. A refusal throws a `VectorCancelRefused`.
export async function reviewVectorCancel(
  request: Omit<VectorCancelRequest, "programs">
): Promise<ReviewedCancel> {
  return reviewCancel(await verifier(), { ...request, programs: DEVNET_VECTOR_PROGRAMS });
}

/// The service's scope setup transactions, reviewed in the page against the ones that the page
/// builds from its own request. A refusal throws a `VectorCreateRefused`.
export async function reviewScopeSetup(
  request: Omit<ScopeSetupRequest, "programs">
): Promise<ReviewedScopeSetup> {
  return reviewSetup(await verifier(), { ...request, programs: DEVNET_VECTOR_PROGRAMS });
}

/// The page payer's signature buffer fill and close, reviewed in the page against the messages that
/// write the owner's signature. A refusal throws a `SignatureBufferRefused`.
export async function reviewSignatureBuffer(
  request: Omit<SignatureBufferRequest, "verifier">
): Promise<string> {
  return reviewBuffer(await verifier(), {
    ...request,
    verifier: DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier,
  });
}

/// The ML-DSA-44 signature buffer of `writer`, derived in the page.
export async function signatureBufferOf(writer: string): Promise<string> {
  return bufferOf(await verifier(), DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier, writer);
}

/// The guard registrations that a direct send of the plan can put before its Verify, built in the
/// page. A guard program that the page does not know throws a `VectorCreateRefused`.
export async function followSetupOf(
  request: Omit<FollowSetupRequest, "registry">
): Promise<ExpectedInstruction[]> {
  return followSetup(await verifier(), readAccount, {
    ...request,
    registry: DEVNET_VECTOR_PROGRAMS.registry,
  });
}

export async function readRegistryInterfaces(
  references: readonly string[],
  organizations: readonly string[]
): Promise<Record<string, unknown>[]> {
  return (await verifier()).registryInterfaces(references, organizations, RPC_URL);
}

/// The digest that `guard.schedule` names and the interface key of each intent, computed in the
/// page from the version accounts, so the service does not choose what a schedule names.
export async function guardStepsOf(request: GuardStepsRequest): Promise<GuardStep[]> {
  return (await verifier()).guardSteps(request, RPC_URL);
}

/// The action that a schedule states, from its stated value in base64, with its digest.
export async function statedActionOf(action: string): Promise<StatedAction> {
  return (await verifier()).statedAction(action, RPC_URL);
}

/// The scope key of `interface`, named as `<id>@^<major>`, which a guard's timing rule names.
export async function interfaceKeyOf(interface_: string): Promise<string> {
  return (await verifier()).interfaceKey(interface_);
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

/// The base64 envelope of the off-chain message that the Ed25519 `owner`'s wallet signed around
/// `text`, or `undefined` for the raw text. Other bytes throw a `VerifyError` named `signedMessage`.
export async function vectorEnvelopeOf(
  owner: string,
  text: string,
  signed: WalletSignature
): Promise<string | undefined> {
  return vectorEnvelope(await verifier(), owner, text, signed);
}

/// The submitted `message`, approved only when it is the reviewed transaction with the owner's
/// signature. A generated key signs only the answer.
export async function approveVectorRelay(
  message: Uint8Array,
  approval: VectorApproval
): Promise<ApprovedRelayTransaction> {
  return (await verifier()).approveVectorRelay(message, RPC_URL, approval);
}
