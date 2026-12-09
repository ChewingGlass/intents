// The surfnet's cheatcodes fund the account that a browser wallet spends from, with SOL and each
// mint that the chosen organizations' lists name. A key that a real wallet holds then needs nothing
// on mainnet.

import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { createStore } from "@sdp/intents-client/store";
import { useSyncExternalStore } from "react";
import { pageRpc } from "@/rpc";
import { ownedBunkers } from "@/verifier";

const FUNDED_LAMPORTS = 10_000_000_000;
const FUNDED_TOKEN_UNITS = 1_000_000_000;

const funded = createStore<ReadonlySet<string>>(new Set());

/// Whether the surfnet funded `address` in this page.
export function useFunded(address: string | null): boolean {
  return useSyncExternalStore(
    funded.subscribe,
    () => address !== null && funded.get().has(address)
  );
}

/// A mint to fund, with the token program that owns it.
export interface FundedMint {
  mint: string;
  program: string;
}

/// Funds the connected wallet's own account and the vault of its first bunker, if it has one, so
/// that it can spend in either mode. Each address is funded once in a page.
export async function fundWallet(owner: string, mints: FundedMint[]): Promise<void> {
  const [owned] = await ownedBunkers(owner, OWNER_ED25519);
  const addresses = owned === undefined ? [owner] : [owner, owned.vault];

  for (const address of addresses.filter((address) => !funded.get().has(address))) {
    await fundOnSurfnet(address, mints);
  }
}

export async function fundOnSurfnet(address: string, mints: FundedMint[]): Promise<void> {
  await cheat("surfnet_setAccount", [address, { lamports: FUNDED_LAMPORTS }]);

  for (const { mint, program } of mints) {
    await cheat("surfnet_setTokenAccount", [
      address,
      mint,
      { amount: FUNDED_TOKEN_UNITS },
      program,
    ]);
  }

  funded.set(new Set([...funded.get(), address]));
}

async function cheat(method: string, params: unknown[]) {
  const body = await pageRpc(method, params);
  const error = typeof body === "object" && body !== null ? Reflect.get(body, "error") : null;

  if (error !== null && error !== undefined) throw new Error(`${method}: ${JSON.stringify(error)}`);
}
