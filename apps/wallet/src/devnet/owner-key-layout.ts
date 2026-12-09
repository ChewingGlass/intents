// Where the bunker program stores what discovery reads: the list of bunkers after the fixed part of
// an owner key account, and the owner fields of a bunker. Discovery reads no other offset.
//
// The values come from `bunker-text` (core commit a3afc26). Phase 2 swaps them for the typed API of
// the off-chain milestone.

import { base58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import type { OwnerKind } from "@/devnet/owner";

const ADDRESS_BYTES = 32;

/// The length of an owner key account before its bunker list, by owner kind. An Ed25519 owner's key
/// account holds only its 8-byte header.
export const KEY_ACCOUNT_FIXED_LENGTH: Record<OwnerKind, number | null> = {
  [OWNER_ED25519]: 8,
  [OWNER_ML_DSA_44]: 21_864,
};

const DISCRIMINATOR_BYTES = 8;
const BUNKER_OWNER_OFFSET = DISCRIMINATOR_BYTES;
const BUNKER_OWNER_KIND_OFFSET = DISCRIMINATOR_BYTES + 33;

/// A bunker's owner fields: the 32 bytes in `owner` and the `owner_kind` byte.
export interface BunkerOwnerFields {
  owner: string;
  ownerKind: number;
}

/// The bunker addresses after the fixed part of a key account, or `null` when the bytes before the
/// list are missing or the list does not end on an address.
export function listedBunkers(data: Uint8Array, fixedLength: number): string[] | null {
  const list = data.subarray(fixedLength);
  if (data.length < fixedLength || list.length % ADDRESS_BYTES !== 0) return null;

  return Array.from({ length: list.length / ADDRESS_BYTES }, (_, index) =>
    base58(list.subarray(index * ADDRESS_BYTES, (index + 1) * ADDRESS_BYTES))
  );
}

/// The owner fields of a bunker's bytes, or `null` when the bytes end before them.
export function bunkerOwnerFields(data: Uint8Array): BunkerOwnerFields | null {
  const ownerKind = data[BUNKER_OWNER_KIND_OFFSET];
  if (ownerKind === undefined) return null;

  return {
    owner: base58(data.subarray(BUNKER_OWNER_OFFSET, BUNKER_OWNER_OFFSET + ADDRESS_BYTES)),
    ownerKind,
  };
}
