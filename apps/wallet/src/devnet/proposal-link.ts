// A proposal of a new bunker owner, as a link to its accept names it. The new owner opens the link
// on any device, and the page reads the proposal back. The bunker's commitment binds every field,
// so a changed link names a proposal that the bunker does not store.

import { fromBase58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import type { OwnerKind } from "@/devnet/owner";

/// The owner that a proposal names: the Ed25519 key, or the SHA-256 of an ML-DSA-44 key.
export interface NewOwnerKey {
  address: string;
  kind: OwnerKind;
}

/// A proposal, and the vault through which the relay finds the bunker.
export interface OwnerProposal {
  vault: string;
  bunker: string;
  owner: NewOwnerKey;
  expiresAt: bigint;
}

const OWNER_KINDS: readonly OwnerKind[] = [OWNER_ED25519, OWNER_ML_DSA_44];

/// The query of the hash route `#accept?…` that names `proposal`.
export function proposalQuery(proposal: OwnerProposal): string {
  return new URLSearchParams({
    vault: proposal.vault,
    bunker: proposal.bunker,
    owner: proposal.owner.address,
    kind: String(proposal.owner.kind),
    expires: String(proposal.expiresAt),
  }).toString();
}

function addressParam(params: URLSearchParams, name: string): string | null {
  const value = params.get(name);
  try {
    return value !== null && fromBase58(value).length === 32 ? value : null;
  } catch {
    return null;
  }
}

/// The proposal that `query` names, or `null` when a field is missing or malformed.
export function proposalOfQuery(query: string): OwnerProposal | null {
  const params = new URLSearchParams(query);
  const [vault, bunker, owner] = ["vault", "bunker", "owner"].map((name) =>
    addressParam(params, name)
  );
  const kind = OWNER_KINDS.find((known) => String(known) === params.get("kind"));
  const expires = params.get("expires");
  if (vault == null || bunker == null || owner == null || kind === undefined) return null;
  if (expires === null || !/^[0-9]{1,20}$/.test(expires)) return null;

  return { vault, bunker, owner: { address: owner, kind }, expiresAt: BigInt(expires) };
}
