// The names that the page shows for addresses: the local wallets', then the entries of the chosen
// organizations' lists (`DESIGN.md`, 4.5). A list only suggests, so no signed text prints its labels.

import type { Wallet } from "@/api";
import type { Suggestion } from "@/labels";

/// The native SOL mint, as the spec takes it: the System program, with 9 decimals.
export const NATIVE_MINT = "11111111111111111111111111111111";
export const NATIVE_DECIMALS = 9;

export function nameOf(address: string, wallets: Wallet[], entries: Suggestion[]): string | null {
  return (
    wallets.find((wallet) => wallet.address === address)?.name ??
    entries.find((entry) => entry.address === address)?.label ??
    null
  );
}

/// The kind that the lists give an address, such as `mint` or `program`, or `null`.
export function kindOf(address: string, entries: Suggestion[]): string | null {
  return entries.find((entry) => entry.address === address)?.kind ?? null;
}

/// The entries of one kind.
export function entriesOf(kind: string, entries: Suggestion[]): Suggestion[] {
  return entries.filter((entry) => entry.kind === kind);
}
