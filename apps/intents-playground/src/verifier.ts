// Verifies a plan's transaction in the browser with `@sdp/intents-verifier`. It reads the chain
// through the page's RPC (`@/rpc`), so the service that planned the transaction takes no part.

import { ownerSignature, type WalletSignature } from "@sdp/intents-client/owner-signature";
import type { SignedText } from "@sdp/intents-client/service";
import {
  type BunkerAddresses,
  type BunkerApproval,
  type BunkerSource,
  type OwnedBunker,
  type OwnerReviewRequest,
  type SigningReviewRequest,
  type VerifiedTransaction,
  Verifier,
} from "@sdp/intents-verifier";
import { PAGE_RPC, SIGNING_RPC } from "@/rpc";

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

/// The owner's signature of `text`, checked against the bytes that the wallet signed with the
/// scheme of the kind that the chain records for the owner.
export async function checkOwnerSignature(
  connected: { wallet: { name: string }; account: { address: string } },
  text: string,
  signed: WalletSignature,
  bunker: string | null
): Promise<SignedText> {
  const owner = connected.account.address;
  const checked = await ownerSignature(
    await verifier(),
    connected.wallet.name,
    owner,
    text,
    signed,
    { rpc: PAGE_RPC, bunker }
  );

  return { signature: checked.signature, signedForm: checked.signedForm };
}

/// The bunker and the vault of `source`, as the bunker program derives them.
export async function bunkerAddresses(source: BunkerSource): Promise<BunkerAddresses> {
  return (await verifier()).bunker(source);
}

/// The bunkers that the key account of `owner` lists and that still name it.
export async function ownedBunkers(owner: string, ownerKind: number): Promise<OwnedBunker[]> {
  return (await verifier()).ownedBunkers(owner, ownerKind, PAGE_RPC);
}

export async function approveBunkerRelay(
  message: Uint8Array,
  approvals: readonly BunkerApproval[]
) {
  return (await verifier()).approveBunkerRelay(message, PAGE_RPC, approvals);
}

export async function reviewOwnerAuthorization<T extends OwnerReviewRequest>(
  request: T,
  candidate: string
) {
  return (await verifier()).reviewOwnerAuthorization(request, candidate, PAGE_RPC);
}

export async function reviewTransaction(message: Uint8Array, request: SigningReviewRequest) {
  return (await verifier()).reviewTransaction(
    message,
    request,
    request.kind === "registry" ? SIGNING_RPC : PAGE_RPC
  );
}
