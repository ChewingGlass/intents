// The bunkers that an owner key owns. The key account lists them for the UI, and the list is a hint:
// a bunker counts only when its own `owner` field names the key, so a stale or false entry shows
// nothing.

import { fail } from "@/devnet/errors";
import type { OwnerKind } from "@/devnet/owner";
import {
  bunkerOwnerFields,
  KEY_ACCOUNT_FIXED_LENGTH,
  listedBunkers,
} from "@/devnet/owner-key-layout";

/// Each read returns `null` when the account is missing, the bunker program does not own it, or it
/// is not of the kind asked for.
export interface AccountReader {
  readKeyAccount(address: string): Promise<Uint8Array | null>;
  readBunker(address: string): Promise<Uint8Array | null>;
}

export interface OwnerKeyRef {
  kind: OwnerKind;
  /// The 32 bytes of `owner` in base58.
  owner: string;
}

/// Derives the address of the key account at `PDA["owner-key", kind, owner]`.
export type KeyAccountAddress = (key: OwnerKeyRef) => Promise<string>;

/// The addresses of the bunkers that `key` owns, in the key account's order. A key with no key
/// account owns none.
export async function discoverBunkers(
  reader: AccountReader,
  keyAccountAddress: KeyAccountAddress,
  key: OwnerKeyRef
): Promise<string[]> {
  const fixedLength = KEY_ACCOUNT_FIXED_LENGTH[key.kind];
  if (fixedLength === null)
    return fail({
      kind: "wallet",
      reason: "The key account layout of this owner kind is unknown.",
    });

  const keyAccount = await reader.readKeyAccount(await keyAccountAddress(key));
  if (keyAccount === null) return [];

  const listed =
    listedBunkers(keyAccount, fixedLength) ??
    fail({ kind: "wallet", reason: "The owner key account's bunker list is invalid." });
  const bunkers = await Promise.all(
    [...new Set(listed)].map(async (address) => ({
      address,
      data: await reader.readBunker(address),
    }))
  );

  return bunkers
    .filter(({ data }) => {
      const fields = data === null ? null : bunkerOwnerFields(data);

      return fields?.owner === key.owner && fields.ownerKind === key.kind;
    })
    .map(({ address }) => address);
}
