// A connected session: the owner's wallet, and the owner's bunker with the relay that sends its
// texts. The page holds no key. Kora pays each network fee, and the vault pays the relay's fee and
// the rent of what a text creates, so setup puts a little SOL in the vault.

import {
  openFromWallet,
  openThroughRelay,
  type RelayedBunker,
  servedBunker,
} from "@/devnet/bunker";
import { describeUnknown } from "@/devnet/errors";
import { forgetKeyPair } from "@/devnet/kept-keys";
import type { Owner } from "@/devnet/owner";
import { lamports, sleep } from "@/devnet/rpc";

export interface Session {
  owner: Owner;
  bunker: RelayedBunker;
  /// Whether this setup opened the vault, so the owner's book does not name it yet.
  opened: boolean;
}

export const SETUP_STEPS = [
  "Connecting your wallet",
  "Funding your vault",
  "Opening your vault",
] as const;

/// What setup waits for: the owner's wallet to approve the one transaction that opens and funds the
/// vault, or SOL at the vault from the faucet. `walletFailure` says why the wallet did not fund it,
/// when it tried.
export type Funding =
  | { kind: "wallet"; lamports: bigint }
  | { kind: "faucet"; vault: string; lamports: bigint; walletFailure: string | null };

export interface SetupHooks {
  /// The index of each step of `SETUP_STEPS` as it starts.
  onStep: (step: number) => void;
  onNeedsFunds: (funding: Funding) => void;
  /// Aborting stops the setup, such as a wait for the faucet.
  signal: AbortSignal;
}

/// What setup moves into the vault: a few relay fees and the rent of a few new accounts, such as
/// token accounts. A stake takes more, which the person adds to the vault.
const VAULT_FLOAT_LAMPORTS = 50_000_000n;
/// A vault that holds less is funded before the session starts.
const VAULT_MINIMUM_LAMPORTS = 10_000_000n;
/// What the owner's wallet keeps beside the float: the network fee, at most the rent of the bunker
/// and its wallet lookup, and the rent-exempt minimum of an account with no data.
const WALLET_RESERVE_LAMPORTS = 5_000n + 5_000_000n + 890_880n;
const FUNDS_POLL_MS = 3000;
/// The key of the page's former fee payer. Kora pays every fee now.
const FORMER_FEE_PAYER = "fee-payer";

/// The wallet plugin connects the owner before this runs, so the first step is already done.
export async function startSession(owner: Owner, hooks: SetupHooks): Promise<Session> {
  void forgetKeyPair(FORMER_FEE_PAYER);

  hooks.onStep(1);
  const served = await servedBunker(owner.account.address);
  const funded =
    BigInt(await lamports(served.vault)) >= VAULT_MINIMUM_LAMPORTS
      ? served
      : await fundVault(owner, served, hooks);

  hooks.onStep(2);
  const bunker = funded.walletRegistered ? funded : await openThroughRelay(owner.account.address);

  return { owner, bunker, opened: !served.walletRegistered };
}

/// The owner's wallet opens and funds the vault in one approval when it can. Otherwise the person
/// funds the vault at the faucet, and the relay opens it.
async function fundVault(
  owner: Owner,
  bunker: RelayedBunker,
  hooks: SetupHooks
): Promise<RelayedBunker> {
  const fromWallet = await fundFromWallet(owner, bunker, hooks);
  if (fromWallet.kind === "funded") return fromWallet.bunker;

  hooks.onNeedsFunds({
    kind: "faucet",
    vault: bunker.vault,
    lamports: VAULT_FLOAT_LAMPORTS,
    walletFailure: fromWallet.failure,
  });
  await waitForFunds(bunker.vault, VAULT_MINIMUM_LAMPORTS, hooks.signal);

  return bunker;
}

/// `skipped` with `failure: null` when the wallet could not try: it signs no transactions, or holds
/// too little devnet SOL.
type WalletFunding =
  | { kind: "funded"; bunker: RelayedBunker }
  | { kind: "skipped"; failure: string | null };

async function fundFromWallet(
  owner: Owner,
  bunker: RelayedBunker,
  hooks: SetupHooks
): Promise<WalletFunding> {
  if (owner.signOwnTransaction === null) return { kind: "skipped", failure: null };

  const held = BigInt(await lamports(owner.account.address));
  if (held < VAULT_FLOAT_LAMPORTS + WALLET_RESERVE_LAMPORTS)
    return { kind: "skipped", failure: null };

  hooks.onNeedsFunds({ kind: "wallet", lamports: VAULT_FLOAT_LAMPORTS });

  try {
    return { kind: "funded", bunker: await openFromWallet(owner, bunker, VAULT_FLOAT_LAMPORTS) };
  } catch (error) {
    return { kind: "skipped", failure: describeUnknown(error) };
  }
}

/// Waits until `address` holds at least `minimum` lamports. Aborting `signal` stops the wait.
async function waitForFunds(address: string, minimum: bigint, signal: AbortSignal): Promise<void> {
  while (BigInt(await lamports(address)) < minimum) await sleep(FUNDS_POLL_MS, signal);
}
