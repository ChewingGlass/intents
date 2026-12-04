// A connected session: the owner's wallet, the page's fee payer, and the owner's bunker. Connecting
// asks the owner's wallet for its address only. The fee payer pays for everything after that.

import { type Connected, connect, type StandardWallet } from "@sdp/intents-client/browser-wallet";
import type { Bunker } from "@sdp/intents-client/service";

import { openBunker } from "@/devnet/bunker";
import { type FeePayer, loadFeePayer, tryAirdrop, waitForFunds } from "@/devnet/fee-payer";
import { LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { transferSol } from "@/devnet/transfer";

export interface Session {
  owner: Connected;
  payer: FeePayer;
  bunker: Bunker;
}

export const SETUP_STEPS = [
  "Connecting your wallet",
  "Funding this page's fee payer",
  "Opening your vault",
  "Moving SOL into your vault",
] as const;

export interface SetupHooks {
  /// The index of each step of `SETUP_STEPS` as it starts.
  onStep: (step: number) => void;
  /// The fee payer's address, when the person must fund it at the web faucet.
  onNeedsFunds: (address: string) => void;
  /// Aborting stops the setup, such as a wait for the faucet.
  signal: AbortSignal;
}

/// Enough to open the bunker. A fee payer that kept its float from an earlier session has it.
const PAYER_MINIMUM_SOL = 0.1;
const AIRDROP_SOL = 1;
/// SOL that the fee payer keeps for fees and the rent it fronts, such as the 0.07 SOL that a stake
/// delegation's plan moves from it. It moves the rest into the vault.
const PAYER_FLOAT_LAMPORTS = 250_000_000n;
const VAULT_MINIMUM_LAMPORTS = 100_000_000n;

export async function startSession(wallet: StandardWallet, hooks: SetupHooks): Promise<Session> {
  hooks.onStep(0);
  const owner = await connect(wallet);

  hooks.onStep(1);
  const payer = await loadFeePayer();
  await fundPayer(payer, PAYER_MINIMUM_SOL, hooks);

  hooks.onStep(2);
  const bunker = await openBunker(owner.account.address, payer);

  hooks.onStep(3);
  await fundVault(payer, bunker.vault, hooks);

  return { owner, payer, bunker };
}

/// Airdrops where the RPC allows it, and otherwise waits for the person to use the web faucet.
async function fundPayer(payer: FeePayer, minimumSol: number, hooks: SetupHooks): Promise<void> {
  if (await tryAirdrop(payer.address, minimumSol, AIRDROP_SOL)) return;

  hooks.onNeedsFunds(payer.address);
  await waitForFunds(payer.address, minimumSol, hooks.signal);
}

/// Moves the fee payer's spare SOL into the vault when the vault holds little. A new owner has an
/// empty vault, so the fee payer may need the faucet again to fill it.
async function fundVault(payer: FeePayer, vault: string, hooks: SetupHooks): Promise<void> {
  if (BigInt(await lamports(vault)) >= VAULT_MINIMUM_LAMPORTS) return;

  const funded = PAYER_FLOAT_LAMPORTS + VAULT_MINIMUM_LAMPORTS;
  await fundPayer(payer, Number(funded) / LAMPORTS_PER_SOL, hooks);

  const spare = BigInt(await lamports(payer.address)) - PAYER_FLOAT_LAMPORTS;
  await transferSol(payer, vault, spare);
}
