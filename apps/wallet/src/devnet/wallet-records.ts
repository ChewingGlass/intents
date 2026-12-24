// What this browser records about an owner's Vector accounts. Discovery never scans the chain, so
// the page remembers the accounts that it created or moved (`recordWallet` of `@intents/client`) and
// the account that the owner used last. A blocked storage leaves discovery to the derived addresses.

import { persisted } from "@intents/client/persisted";
import { z } from "zod";

const activeWallet = (owner: string) =>
  persisted(`intents:vector-active:${owner}`, z.array(z.string()));

export const lastActiveWallet = (owner: string): string | null =>
  activeWallet(owner).read()?.[0] ?? null;

export const rememberActiveWallet = (owner: string, wallet: string): void =>
  activeWallet(owner).write([wallet]);
