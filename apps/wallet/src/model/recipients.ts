// The labeled addresses that a send under an `in label book` limit can pay and get the funds back
// from. A limit names the kind of the entries that it admits, or any kind.

import { isRecipientKind } from "@intents/command/model/recipients";
import type { LabeledAddress } from "@intents/command/model/wallet";

import type { OwnScope } from "@/model/scope-state";

export type BookEntry = Pick<LabeledAddress, "address" | "kind">;

/// The kind that `scope.story.sendToLabeled` names, which a send to labeled addresses uses.
export const RECIPIENT_KIND = "wallet";

/// The addresses that a send under a limit of `kind` can pay: each entry of that kind, or, for a
/// limit of any kind (`null`), each entry of a kind that can receive funds. The vault and its own
/// scope hold no funds that can come back, so neither counts.
export function recipientsOf(
  book: readonly BookEntry[],
  kind: string | null,
  own: OwnScope
): string[] {
  const admits = (held: string) => (kind === null ? isRecipientKind(held) : held === kind);

  return book
    .filter(({ address }) => address !== own.vault && address !== own.scope)
    .filter((entry) => admits(entry.kind))
    .map(({ address }) => address);
}

/// How many addresses a send under a limit of one of `kinds` can pay.
export const recipientCount = (
  book: readonly BookEntry[],
  kinds: readonly (string | null)[],
  own: OwnScope
): number => new Set(kinds.flatMap((kind) => recipientsOf(book, kind, own))).size;
