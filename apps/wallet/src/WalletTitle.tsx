// A bunker's name, as its own label book gives it.

import { useBook } from "@/devnet/queries";
import type { VectorWallet } from "@/devnet/vector";
import { type WalletName, walletLabel } from "./model/wallet-label";

export function useWalletLabel(wallet: VectorWallet): WalletName {
  return walletLabel(wallet, useBook(wallet.vault).data);
}

/// A stored label shows as a name. The index name that stands in for a missing label shows dimmed,
/// with a note.
export function WalletTitle(props: { label: WalletName }) {
  switch (props.label.kind) {
    case "stored":
    case "unread":
      return <span className="type-body-sm-strong">{props.label.name}</span>;
    case "fallback":
      return (
        <span className="flex flex-wrap items-baseline gap-xs">
          <span className="type-body-sm text-subtle italic">{props.label.name}</span>
          <span className="type-body-xs text-subtle">No name yet</span>
        </span>
      );
  }

  return assertNever(props.label);
}

function assertNever(value: never): never {
  throw new Error(`Unhandled wallet name ${JSON.stringify(value)}`);
}
