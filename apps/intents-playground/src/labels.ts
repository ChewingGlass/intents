// Labels (`DESIGN.md`, 4.5). A signer's own book holds the only labels that its signed text prints.
// An organization's list only suggests values for an interface's inputs, because its publisher could
// name a worthless mint USDC.

import type { Input, LabelEntry } from "@sdp/intents-client/service";

/// An organization list's entry, with the organization that publishes the list.
export interface Suggestion extends LabelEntry {
  publisher: string;
}

/// The organization that publishes `chewing.glass/assets`.
export function publisherOf(listId: string): string {
  return listId.split("/")[0] ?? listId;
}

export function suggestionsOf(listId: string, entries: LabelEntry[]): Suggestion[] {
  return entries.map((entry) => ({ ...entry, publisher: publisherOf(listId) }));
}

/// The kind of an input's entries: its label kind, or `mint` for a mint, or else `null`.
export function entryKind(input: Input): string | null {
  return input.labelKind ?? (input.type === "mint" ? "mint" : null);
}
