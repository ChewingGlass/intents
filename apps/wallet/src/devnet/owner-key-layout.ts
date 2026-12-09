// Where the bunker program stores what discovery reads: the list of bunkers after the fixed part of
// an owner key account, and the owner fields of a bunker. Discovery reads no other offset.
//
// PLACEHOLDER: the values below are the layout onchain today, or `null` where the new layout is not
// known. Replace them with the constants that the core milestone publishes.

import { base58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import type { OwnerKind } from "@/devnet/owner";

const ADDRESS_BYTES = 32;

/// The length of an owner key account before its bunker list, by owner kind. `null` while an
/// Ed25519 owner's header-only key account has no published layout.
export const KEY_ACCOUNT_FIXED_LENGTH: Record<OwnerKind, number | null> = {
  [OWNER_ED25519]: null,
  [OWNER_ML_DSA_44]: 21_864,
};

const BUNKER_OWNER_OFFSET = 8;
const BUNKER_OWNER_KIND_OFFSET = 41;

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
