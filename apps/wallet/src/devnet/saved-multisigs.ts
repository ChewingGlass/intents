// The multisigs that the person added, with the names they gave them, kept in browser storage under
// the vault. Devnet holds everything else about them. A browser that blocks storage keeps the list
// for this page load only.

import { z } from "zod";

export interface SavedMultisig {
  name: string;
  address: string;
}

const Saved = z.array(z.object({ name: z.string(), address: z.string() }));

const keyOf = (vault: string) => `bunker-wallet.multisigs.${vault}`;

export function savedMultisigs(vault: string): SavedMultisig[] {
  try {
    const parsed = Saved.safeParse(JSON.parse(localStorage.getItem(keyOf(vault)) ?? "[]"));
    return parsed.success ? parsed.data : [];
  } catch {
    return [];
  }
}

export function saveMultisigs(vault: string, multisigs: SavedMultisig[]): void {
  try {
    localStorage.setItem(keyOf(vault), JSON.stringify(multisigs));
  } catch {
    // The list stays in the page.
  }
}
