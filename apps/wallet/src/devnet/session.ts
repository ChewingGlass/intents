// A connected session: the owner's wallet, the page's fee payer, and the owner's bunker. Connecting
// asks the owner's wallet for its address only. The fee payer pays for everything after that.

import { type Connected, connect, type StandardWallet } from "@sdp/intents-client/browser-wallet";
import type { Bunker } from "@sdp/intents-client/service";

import { openBunker } from "@/devnet/bunker";
import { type FeePayer, loadFeePayer, tryAirdrop, waitForFunds } from "@/devnet/fee-payer";
import { lamports } from "@/devnet/rpc";
import { transferSol } from "@/devnet/transfer";

export interface Session {
  owner: Connected;
  payer: FeePayer;
  bunker: Bunker;
  /// Why the page did not fund the vault, when it did not. The vault still works with SOL that
  /// someone sends it.
  vaultFunding: string | null;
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

/// Below the float, so a fee payer that kept its float from an earlier session needs no faucet.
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
  if (!(await tryAirdrop(payer.address, PAYER_MINIMUM_SOL, AIRDROP_SOL))) {
    hooks.onNeedsFunds(payer.address);
    await waitForFunds(payer.address, PAYER_MINIMUM_SOL, hooks.signal);
  }

  hooks.onStep(2);
  const bunker = await openBunker(owner.account.address, payer);

  hooks.onStep(3);
  const vaultFunding = await fundVault(payer, bunker.vault);

  return { owner, payer, bunker, vaultFunding };
}

/// Moves the fee payer's spare SOL into the vault when the vault holds little. Returns why it did
/// not, or `null`.
async function fundVault(payer: FeePayer, vault: string): Promise<string | null> {
  const [vaultHeld, payerHeld] = await Promise.all([lamports(vault), lamports(payer.address)]);
  if (BigInt(vaultHeld) >= VAULT_MINIMUM_LAMPORTS) return null;

  const spare = BigInt(payerHeld) - PAYER_FLOAT_LAMPORTS;
  if (spare <= 0n) return "the fee payer has no spare SOL";

  await transferSol(payer, vault, spare);

  return null;
}
