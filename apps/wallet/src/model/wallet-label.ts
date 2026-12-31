// The name of an owner's wallet, and the owner's other wallets as a command offers them.

import { scopeName } from "@intents/client/open-bunker";
import type { LabeledAddress, Sibling } from "@intents/command/model/wallet";

import type { VectorWallet } from "@/devnet/vector";

type LabelledWallet = Pick<VectorWallet, "vault" | "index">;

/// The kind of the own scope's entry, which the open text of a bunker writes.
export const SCOPE_BOOK_KIND = "scope";

/// `stored` is the label of the vault in its own book. `fallback` is the index name, which the book
/// does not hold. `unread` is the index name while the book loads.
export type WalletName =
  | { kind: "stored"; name: string }
  | { kind: "fallback"; name: string }
  | { kind: "unread"; name: string };

export function walletLabel(
  wallet: LabelledWallet,
  book: readonly LabeledAddress[] | undefined
): WalletName {
  const name = `Bunker ${wallet.index}`;
  if (book === undefined) return { kind: "unread", name };

  const own = book.find((entry) => entry.address === wallet.vault);
  return own === undefined ? { kind: "fallback", name } : { kind: "stored", name: own.name };
}

/// The label that the open text gives the wallet's own scope, when the book is read and holds no
/// entry for the scope. A bunker that opened before the open text wrote that entry has none.
export function unnamedScope(
  wallet: LabelledWallet & Pick<VectorWallet, "scope">,
  book: readonly LabeledAddress[] | undefined
): string | null {
  if (book === undefined || book.some((entry) => entry.address === wallet.scope.address))
    return null;

  return scopeName(walletLabel(wallet, book).name, wallet.index);
}

/// `books` holds the book of each wallet, in the order of `wallets`.
export function siblingsOf(
  wallets: readonly LabelledWallet[],
  books: readonly (readonly LabeledAddress[] | undefined)[],
  current: string
): Sibling[] {
  return wallets
    .map((wallet, at) => ({ name: walletLabel(wallet, books[at]).name, address: wallet.vault }))
    .filter((sibling) => sibling.address !== current);
}
