// The name of an owner's wallet, and the owner's other wallets as a command offers them.

import type { Contact, Sibling } from "@intents/command/model/wallet";

import type { VectorWallet } from "@/devnet/vector";

type LabelledWallet = Pick<VectorWallet, "vault" | "index">;

/// The label of a vault in its own book, or the index that names the account.
export function walletLabel(wallet: LabelledWallet, book: readonly Contact[] | undefined): string {
  const own = book?.find((entry) => entry.address === wallet.vault);
  return own?.name ?? `Bunker ${wallet.index}`;
}

/// `books` holds the book of each wallet, in the order of `wallets`.
export function siblingsOf(
  wallets: readonly LabelledWallet[],
  books: readonly (readonly Contact[] | undefined)[],
  current: string
): Sibling[] {
  return wallets
    .map((wallet, at) => ({ name: walletLabel(wallet, books[at]), address: wallet.vault }))
    .filter((sibling) => sibling.address !== current);
}
