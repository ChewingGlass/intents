// `@sdp/intents-verifier` in the browser. The page derives the bunker's addresses itself, so a
// service cannot have the wallet show another vault as the owner's.

import { ownerSignature, type WalletSignature } from "@sdp/intents-client/owner-signature";
import type { SignedText } from "@sdp/intents-client/service";
import { type BunkerApproval, type OwnerReviewRequest, Verifier } from "@sdp/intents-verifier";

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

/// The bunker and the vault of `owner`, as the bunker program derives them.
export async function bunkerAddresses(owner: string): Promise<{ bunker: string; vault: string }> {
  return (await verifier()).bunker(owner);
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

/// The owner's signature of `text`, checked against the bytes that the wallet signed with the
/// module's code for the owner's kind. A stored-key owner's key is in the bunker's key account,
/// which the page does not read yet.
export async function checkOwnerSignature(
  owner: Pick<OwnerSigner, "wallet" | "kind" | "address">,
  text: string,
  signed: WalletSignature
): Promise<SignedText> {
  const key = { kind: owner.kind, address: owner.address, storedKey: null };

  return ownerSignature(await verifier(), owner.wallet.name, key, text, signed);
}

export async function approveBunkerRelay(message: Uint8Array, approval: BunkerApproval) {
  return (await verifier()).approveBunkerRelay(message, RPC_URL, [approval]);
}
