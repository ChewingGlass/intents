// What this browser records about an owner's Vector accounts. Discovery never scans the chain, so
// the page remembers the accounts that it created or moved, the scopes that the owner chose, and
// the account that the owner used last. A blocked storage leaves discovery to the derived addresses.

import { z } from "zod";

const RECORDED_LIMIT = 40;
const SCOPE_LIMIT = 4;

const Strings = z.array(z.string());

function read(key: string): string[] {
  try {
    const stored = Strings.safeParse(JSON.parse(localStorage.getItem(key) ?? "[]"));

    return stored.success ? stored.data : [];
  } catch {
    return [];
  }
}

function write(key: string, values: readonly string[]): void {
  try {
    localStorage.setItem(key, JSON.stringify(values));
  } catch {
    // The page works without storage.
  }
}

const walletsKey = (owner: string) => `intents:vector-wallets:${owner}`;
const scopesKey = (owner: string) => `intents:vector-scopes:${owner}`;
const activeKey = (owner: string) => `intents:vector-active:${owner}`;

export const recordedWallets = (owner: string): string[] => read(walletsKey(owner));

export function recordWallet(owner: string, wallet: string): void {
  write(
    walletsKey(owner),
    [wallet, ...recordedWallets(owner).filter((entry) => entry !== wallet)].slice(0, RECORDED_LIMIT)
  );
}

export const chosenScopes = (owner: string): string[] => read(scopesKey(owner));

export function chooseScope(owner: string, scope: string): void {
  write(
    scopesKey(owner),
    [scope, ...chosenScopes(owner).filter((entry) => entry !== scope)].slice(0, SCOPE_LIMIT)
  );
}

export function lastActiveWallet(owner: string): string | null {
  return read(activeKey(owner))[0] ?? null;
}

export function rememberActiveWallet(owner: string, wallet: string): void {
  write(activeKey(owner), [wallet]);
}
