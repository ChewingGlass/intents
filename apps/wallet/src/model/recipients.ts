// The labeled addresses that a send "only to labeled addresses" can pay and get the funds back from.

import { isRecipientKind } from "@intents/command/model/recipients";
import type { LabeledAddress } from "@intents/command/model/wallet";

import type { OwnScope } from "@/model/scope-state";

/// Whether a label of `kind` on `address` names a recipient: neither the vault nor its own scope,
/// and no account of a kind that cannot receive funds, such as the scope that `bunker.open` labels.
export const isRecipient = (address: string, kind: string, own: OwnScope): boolean =>
  address !== own.vault && address !== own.scope && isRecipientKind(kind);

export function labeledRecipients(
  book: readonly Pick<LabeledAddress, "address" | "kind">[],
  own: OwnScope
): string[] {
  return book
    .filter(({ address, kind }) => isRecipient(address, kind, own))
    .map(({ address }) => address);
}
