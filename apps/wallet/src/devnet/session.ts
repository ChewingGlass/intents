// A connected session: the owner's wallet, the page's fee payer, and the owner's bunker. Connecting
// asks the owner's wallet for its address only. The fee payer pays for everything after that.

import {
  type Connected,
  connect,
  type StandardWallet,
  signsTransactions,
} from "@sdp/intents-client/browser-wallet";
import type { Bunker } from "@sdp/intents-client/service";

import { openBunker } from "@/devnet/bunker";
import { type FeePayer, loadFeePayer, tryAirdrop, waitForFunds } from "@/devnet/fee-payer";
import { LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { transferFromWallet, transferSol } from "@/devnet/transfer";
import { describeUnknown } from "@/devnet/errors";
import { bunkerAddresses } from "@/devnet/verifier";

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

/// `walletFailure` says why the owner's wallet did not fund the fee payer, when it tried.
export type Funding =
  | { kind: "wallet"; lamports: bigint }
  | { kind: "faucet"; address: string; walletFailure: string | null };

export interface SetupHooks {
  /// The index of each step of `SETUP_STEPS` as it starts.
  onStep: (step: number) => void;
  /// What the fee payer waits for: the owner's wallet to approve a transfer, or the person to use
  /// the web faucet.
  onNeedsFunds: (funding: Funding) => void;
  /// Aborting stops the setup, such as a wait for the faucet.
  signal: AbortSignal;
}

/// Enough to open the bunker. A fee payer that kept its float from an earlier session has it.
const PAYER_MINIMUM_LAMPORTS = 100_000_000n;
const AIRDROP_SOL = 1;
/// What the owner's wallet keeps after it funds the fee payer: its fee, and the rent-exempt
/// minimum of an account with no data.
const WALLET_RESERVE_LAMPORTS = 5_000n + 890_880n;
/// SOL that the fee payer keeps for fees and the rent it fronts, such as the 0.07 SOL that a stake
/// delegation's plan moves from it. It moves the rest into the vault.
const PAYER_FLOAT_LAMPORTS = 250_000_000n;
const VAULT_MINIMUM_LAMPORTS = 100_000_000n;

export async function startSession(wallet: StandardWallet, hooks: SetupHooks): Promise<Session> {
  hooks.onStep(0);
  const owner = await connect(wallet);

  hooks.onStep(1);
  const payer = await loadFeePayer();
  const { vault } = await bunkerAddresses(owner.account.address);
  const vaultFunded = BigInt(await lamports(vault)) >= VAULT_MINIMUM_LAMPORTS;
  const target = vaultFunded
    ? PAYER_MINIMUM_LAMPORTS
    : PAYER_FLOAT_LAMPORTS + VAULT_MINIMUM_LAMPORTS;
  await fundPayer(owner, payer, target, hooks);

  hooks.onStep(2);
  const bunker = await openBunker(owner.account.address, payer);

  hooks.onStep(3);
  if (!vaultFunded) {
    const spare = BigInt(await lamports(payer.address)) - PAYER_FLOAT_LAMPORTS;
    await transferSol(payer, bunker.vault, spare);
  }

  return { owner, payer, bunker };
}

/// Tops the fee payer up to `target` in one step: an airdrop where the RPC allows it, then a
/// transfer from the owner's wallet when it holds enough devnet SOL, and otherwise the web faucet.
async function fundPayer(
  owner: Connected,
  payer: FeePayer,
  target: bigint,
  hooks: SetupHooks
): Promise<void> {
  const held = BigInt(await lamports(payer.address));
  if (held >= target) return;

  const targetSol = Number(target) / LAMPORTS_PER_SOL;
  if (await tryAirdrop(payer.address, targetSol, AIRDROP_SOL)) return;

  const fromWallet = await fundFromWallet(owner, payer.address, target - held, hooks);
  const arrived = BigInt(await lamports(payer.address)) >= target;
  if (fromWallet === FUNDED && arrived) return;

  const walletFailure =
    fromWallet === FUNDED ? "the transfer landed short of what the page needs" : fromWallet;
  hooks.onNeedsFunds({ kind: "faucet", address: payer.address, walletFailure });
  await waitForFunds(payer.address, targetSol, hooks.signal);
}

const FUNDED = "funded";

/// `FUNDED`, or why the wallet did not fund the fee payer, or `null` when it could not try: it
/// signs no transactions, or holds too little devnet SOL.
async function fundFromWallet(
  owner: Connected,
  payer: string,
  needed: bigint,
  hooks: SetupHooks
): Promise<string | null> {
  if (!signsTransactions(owner)) return null;
  if (BigInt(await lamports(owner.account.address)) < needed + WALLET_RESERVE_LAMPORTS) return null;

  hooks.onNeedsFunds({ kind: "wallet", lamports: needed });

  try {
    await transferFromWallet(owner, payer, needed);
    return FUNDED;
  } catch (error) {
    return describeUnknown(error);
  }
}
