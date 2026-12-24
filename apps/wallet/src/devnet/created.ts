// The accounts that this page created for a vault, such as a collectible's asset, kept in this
// browser. A Core asset has no address that the page can derive, so the page reads the ones it
// made with the vault's other accounts. One that someone else sends the vault does not show.

import { persisted } from "@intents/client/persisted";
import { z } from "zod";

const MAX_KEPT = 64;

const created = (vault: string) => persisted(`created:${vault}`, z.array(z.string()));

export const createdAccounts = (vault: string): string[] => created(vault).read() ?? [];

export function rememberCreated(vault: string, addresses: string[]): void {
  if (addresses.length === 0) return;

  created(vault).write([...new Set([...addresses, ...createdAccounts(vault)])].slice(0, MAX_KEPT));
}
