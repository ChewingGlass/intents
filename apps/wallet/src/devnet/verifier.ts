// `@sdp/intents-verifier` in the browser. The page derives the bunker's addresses itself, so a
// service cannot have the wallet show another vault as the owner's.

import { ownerSignature, type WalletSignature } from "@sdp/intents-client/owner-signature";
import type { SignedOpen } from "@sdp/intents-client/service";
import {
  type BunkerAddresses,
  type BunkerApproval,
  type BunkerSource,
  type IntentAmountsRequest,
  type OwnedBunker,
  type OwnerReviewRequest,
  type SigningReviewRequest,
  Verifier,
} from "@sdp/intents-verifier";

import { RPC_URL } from "@/devnet/config";
import type { OwnerSigner } from "@/devnet/owner";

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

/// The bunker and the vault of `source`, as the bunker program derives them.
export async function bunkerAddresses(source: BunkerSource): Promise<BunkerAddresses> {
  return (await verifier()).bunker(source);
}

/// The bunkers that the key account of `owner` lists and that still name it.
export async function ownedBunkers(owner: string, ownerKind: number): Promise<OwnedBunker[]> {
  return (await verifier()).ownedBunkers(owner, ownerKind, RPC_URL);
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

export async function reviewOwnerAuthorization<T extends OwnerReviewRequest>(
  request: T,
  candidate: string
) {
  return (await verifier()).reviewOwnerAuthorization(request, candidate, RPC_URL);
}

export async function resolveIntentAmounts(intent: IntentAmountsRequest, payer: string) {
  return (await verifier()).resolveIntentAmounts(intent, payer, RPC_URL);
}

/// The owner's signature of `text`, checked against the bytes that the wallet signed with the
/// module's code for the kind that the chain records. The module reads that kind from the bunker
/// account, and a stored key from the bunker's key account, so the wallet names neither. `bunker`
/// is the bunker that the text runs, or `null` before it opens.
export async function checkOwnerSignature(
  owner: Pick<OwnerSigner, "wallet" | "address">,
  text: string,
  signed: WalletSignature,
  bunker: string | null
): Promise<SignedOpen> {
  return ownerSignature(await verifier(), owner.wallet.name, owner.address, text, signed, {
    rpc: RPC_URL,
    bunker,
  });
}

export async function approveBunkerRelay(message: Uint8Array, approval: BunkerApproval) {
  return (await verifier()).approveBunkerRelay(message, RPC_URL, [approval]);
}

export async function reviewTransaction(message: Uint8Array, request: SigningReviewRequest) {
  return (await verifier()).reviewTransaction(message, request, RPC_URL);
}
