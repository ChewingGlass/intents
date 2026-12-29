// The multisigs that the person follows: the addresses that the owner's own book labels with the
// multisig kind. Their label is their name, and devnet holds everything else about them.

import { SCOPE_LABEL_KIND } from "@intents/command/model/live";
import type { Offered } from "@intents/command/model/offered";
import type { RowAddress } from "@intents/command/row-actions";

import type { LabeledAddress, MultisigAccount } from "@/data";
import type { MultisigReading } from "@/devnet/multisig-reading";
import { useMultisigs } from "@/devnet/queries";

export interface FollowedMultisigs {
  /** The followed multisigs that devnet answered for. */
  multisigs: MultisigAccount[];
  /** The followed addresses that devnet has not answered for yet. */
  reading: string[];
  error: Error | null;
}

export const followedEntries = (book: readonly LabeledAddress[]): LabeledAddress[] =>
  book.filter((entry) => entry.kind === SCOPE_LABEL_KIND);

/// A new label keeps the multisig kind, so the multisig stays followed.
export const followedRow = (multisig: { address: string; name: string }): RowAddress => ({
  kind: "address",
  address: multisig.address,
  name: multisig.name,
  bookKind: SCOPE_LABEL_KIND,
});

/// `reads` holds a read for each followed entry of `book`, in the book's order.
export function namedMultisigs(
  book: readonly LabeledAddress[],
  reads: readonly (MultisigReading | undefined)[]
): MultisigAccount[] {
  return followedEntries(book).flatMap((entry, at) => {
    const read = reads[at];
    return read === undefined ? [] : [{ ...read, name: entry.name }];
  });
}

export function useFollowedMultisigs(
  book: readonly LabeledAddress[],
  vault: string,
  offered: Offered | undefined
): FollowedMultisigs {
  const followed = followedEntries(book);
  const reads = useMultisigs(
    followed.map((entry) => entry.address),
    vault,
    offered
  );

  return {
    multisigs: namedMultisigs(
      book,
      reads.map((read) => read.data)
    ),
    reading: followed
      .filter((_, at) => reads[at]?.isPending ?? false)
      .map((entry) => entry.address),
    error: reads.find((read) => read.error !== null)?.error ?? null,
  };
}
