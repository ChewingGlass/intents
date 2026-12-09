// `@sdp/intents-verifier` in the browser. The page derives the bunker's addresses itself, so a
// service cannot have the wallet show another vault as the owner's.

import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import {
  OWNER_ED25519,
  ownerSignature,
  type WalletSignature,
} from "@sdp/intents-client/owner-signature";
import type { SignedText } from "@sdp/intents-client/service";
import {
  type BunkerApproval,
  type OwnerReviewRequest,
  type StoredOwnerKey,
  Verifier,
} from "@sdp/intents-verifier";

import { BUNKER_PROGRAM } from "@/data";
import { utf8 } from "@/devnet/bytes";
import { RPC_URL } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { OwnerSigner } from "@/devnet/owner";
import { accountInfo } from "@/devnet/rpc";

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
/// module's code for the owner's kind. A stored-key owner's key is in the bunker's key account.
export async function checkOwnerSignature(
  owner: Pick<OwnerSigner, "wallet" | "kind" | "address">,
  text: string,
  signed: WalletSignature
): Promise<SignedText> {
  const key = { kind: owner.kind, address: owner.address, storedKey: await storedKey(owner) };

  return ownerSignature(await verifier(), owner.wallet.name, key, text, signed);
}

/// The key account holds a version header, then the public key, then its prepared form.
const OWNER_KEY_HEADER_LEN = 8;
const ML_DSA_44_PUBLIC_KEY_LEN = 1312;

/// The public key in the owner's key account, or `null` for an Ed25519 owner. The module checks
/// that its SHA-256 is the owner, so an RPC that returns another key fails the check.
async function storedKey(
  owner: Pick<OwnerSigner, "kind" | "address">
): Promise<StoredOwnerKey | null> {
  if (owner.kind === OWNER_ED25519) return null;

  const seeds = [utf8("owner-key"), Uint8Array.of(owner.kind), fromBase58(owner.address)];
  const account = await accountInfo(await programAddress(BUNKER_PROGRAM, seeds));
  if (account === null || account.owner !== BUNKER_PROGRAM)
    return fail({ kind: "wallet", reason: "The owner's key is not registered with the bunker." });

  const end = OWNER_KEY_HEADER_LEN + ML_DSA_44_PUBLIC_KEY_LEN;

  return { publicKey: fromBase64(account.data[0]).slice(OWNER_KEY_HEADER_LEN, end) };
}

export async function approveBunkerRelay(message: Uint8Array, approval: BunkerApproval) {
  return (await verifier()).approveBunkerRelay(message, RPC_URL, [approval]);
}
