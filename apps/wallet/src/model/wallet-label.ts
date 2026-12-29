// The name of an owner's wallet, and the owner's other wallets as a command offers them.

import type { LabeledAddress, Sibling } from "@intents/command/model/wallet";

import type { VectorWallet } from "@/devnet/vector";

type LabelledWallet = Pick<VectorWallet, "vault" | "index">;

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
