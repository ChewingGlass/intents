// A text prints the labels of the vault's own book. A change to the book moves the wallet's nonce,
// so a text that the owner signed before the change cannot run. The page plans again when the book
// changes, and names the book change when a signed text fails for it.

import type { LabeledAddress } from "@/data";
import { DevnetError, fail } from "@/devnet/errors";
import { readBook } from "@/devnet/registry-labels";

/// The book's entries in their order, which changes whenever the book's account changes.
export function bookFingerprint(book: readonly LabeledAddress[]): string {
  return JSON.stringify(book.map((entry) => [entry.address, entry.name, entry.kind]));
}

/// Sends a text that the owner signed with the book `signedBook`. A stale nonce after the book
/// changed fails as `bookChanged`. The page reads the book only on that failure.
export async function sendingSignedWithBook<T>(
  vault: string,
  signedBook: string,
  send: () => Promise<T>
): Promise<T> {
  try {
    return await send();
  } catch (error) {
    if (!(error instanceof DevnetError) || error.failure.kind !== "staleNonce") throw error;

    if (bookFingerprint(await readBook(vault)) !== signedBook) fail({ kind: "bookChanged" });

    throw error;
  }
}
