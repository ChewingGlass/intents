// A connected session: the owner's wallet and the owner's Vector account. The page holds no key.
// The owner's text verifier checks each signed text, Kora pays each network fee, and the vault pays
// the relay's fee and the rent of what a text creates, so setup puts a little SOL in the vault.

import { startsAutomatically } from "@intents/client/vector-confirmed-wallet";
import { describeUnknown, fail } from "@/devnet/errors";
import type { OwnerSigner } from "@/devnet/owner";
import { landAsPayer, type PostQuantumAccess, requireFunds, routeOf } from "@/devnet/payer";
import { lamports, sleep } from "@/devnet/rpc";
import type { NewWalletScope } from "@/devnet/scope-choice";
import { sendCompiledFromWallet, sendFromWallet, transfer } from "@/devnet/transfer";
import {
  createScopedWallet,
  createWallet,
  discoverWallets,
  nextOwnIndex,
  unusedScopeIndex,
  type VectorWallet,
} from "@/devnet/vector";
import {
  lastActiveWallet,
  recordedWallets,
  recordWallet,
  rememberActiveWallet,
} from "@/devnet/wallet-records";

export interface Session {
  owner: OwnerSigner;
  /// The Vector account that the pages act as. `wallet.vault` holds the funds.
  wallet: VectorWallet;
  /// Every account of the owner that discovery found, including `wallet`.
  wallets: readonly VectorWallet[];
  /// Set for an ML-DSA-44 owner. The page's payer writes the signature buffer of a relayed text and
  /// lands the messages that the relay does not send.
  postQuantum?: PostQuantumAccess;
}

/// What the payer of an ML-DSA-44 owner holds before it lands the messages that open an account.
const PAYER_MINIMUM_LAMPORTS = 50_000_000n;

export const SETUP_STEPS = [
  "Connecting your wallet",
  "Finding your wallets",
  "Opening your vault",
] as const;

/// What setup waits for: the owner's wallet to approve the transaction that funds the vault, or SOL
/// at the vault from the faucet. `walletFailure` says why the wallet did not fund it, when it tried.
export type Funding =
  | { kind: "wallet"; lamports: bigint }
  | { kind: "faucet"; vault: string; lamports: bigint; walletFailure: string | null };

export interface SetupHooks {
  /// The index of each step of `SETUP_STEPS` as it starts.
  onStep: (step: number) => void;
  onNeedsFunds: (funding: Funding) => void;
  /// Answers with the scope of a new account, once the page finds that the owner has none.
  askScope: () => Promise<NewWalletScope>;
  /// Aborting stops the setup, such as a wait for the faucet.
  signal: AbortSignal;
}

/// What setup moves into the vault: a few relay fees and the rent of a few new accounts, such as
/// token accounts. A stake takes more, which the person adds to the vault.
const VAULT_FLOAT_LAMPORTS = 50_000_000n;
/// A vault that holds less is funded before the session starts.
const VAULT_MINIMUM_LAMPORTS = 10_000_000n;
/// What the owner's wallet keeps beside the float: the network fee, the rent of the Vector account
/// and its label book, and the rent-exempt minimum of an account with no data.
const WALLET_RESERVE_LAMPORTS = 5_000n + 7_000_000n + 890_880n;
/// What an owner's wallet with too little devnet SOL is asked for. It covers the open of an account
/// and the float of its vault, so the person sends SOL once.
const OPENING_LAMPORTS = 80_000_000n;
/// The rent and the fees of a scope with its guard and of the wallet that follows it.
const SCOPED_WALLET_LAMPORTS = 70_000_000n;
const FUNDS_POLL_MS = 3000;

/// The accounts that the owner's key opens.
export function findWallets(
  owner: OwnerSigner,
  access?: PostQuantumAccess
): Promise<VectorWallet[]> {
  return discoverWallets(routeOf(owner, access), recordedWallets(owner.address));
}

/// Whether the page can act as `wallet` before the owner selects it.
export const startsUnasked = (owner: OwnerSigner, wallet: VectorWallet): boolean =>
  startsAutomatically(wallet, recordedWallets(owner.address));

/// The account to act as: the one that the owner used last, then the first. An account that the
/// owner must select first does not count.
export function accountToStart(
  owner: OwnerSigner,
  wallets: readonly VectorWallet[]
): VectorWallet | null {
  const last = lastActiveWallet(owner.address);
  const startable = wallets.filter((wallet) => startsUnasked(owner, wallet));

  return startable.find((wallet) => wallet.address === last) ?? startable[0] ?? null;
}

/// Opens the account at index 0 with an own scope. The owner's wallet signs and pays the transaction,
/// because the account does not exist yet to pay its own relay fee. An ML-DSA-44 owner's payer does.
export async function openFirstWallet(
  owner: OwnerSigner,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  return openWallet(owner, 0, null, access);
}

/// Opens the account at `index`, registered with each guard of `follows`, and records it so that
/// discovery lists it. The create sends `fundLamports` to the vault, so that the vault pays the rent
/// of its first text.
export async function openWallet(
  owner: OwnerSigner,
  index: number,
  follows: string | null,
  access?: PostQuantumAccess,
  fundLamports?: bigint
): Promise<VectorWallet> {
  const payer = access === undefined ? owner.address : access.payer.address;
  const { wallet, messages } = await createWallet(
    routeOf(owner, access),
    index,
    follows,
    payer,
    fundLamports
  );

  if (access === undefined) {
    await requireOwnerFunds(owner, WALLET_RESERVE_LAMPORTS + (fundLamports ?? 0n));
    for (const message of messages) await sendCompiledFromWallet(owner, message);
  } else {
    await requireFunds(access.payer, PAYER_MINIMUM_LAMPORTS);
    await landAsPayer(access.payer, messages);
  }

  recordWallet(owner.address, wallet.address);

  return wallet;
}

async function requireOwnerFunds(owner: OwnerSigner, minimum: bigint): Promise<void> {
  if (BigInt(await lamports(owner.address)) >= minimum) return;

  fail({
    kind: "wallet",
    reason: `${owner.wallet.name} holds too little devnet SOL to open a wallet. Send ${Number(OPENING_LAMPORTS) / 1e9} SOL to ${owner.address}, then try again.`,
  });
}

/// Funds the vault: from the owner's wallet when it can, and otherwise at the faucet.
export async function fundVault(
  owner: OwnerSigner,
  wallet: VectorWallet,
  hooks: SetupHooks
): Promise<void> {
  if (BigInt(await lamports(wallet.vault)) >= VAULT_MINIMUM_LAMPORTS) return;

  const funding = await fundFromWallet(owner, wallet, hooks);
  if (funding.kind === "funded") return;

  hooks.onNeedsFunds({
    kind: "faucet",
    vault: wallet.vault,
    lamports: VAULT_FLOAT_LAMPORTS,
    walletFailure: funding.failure,
  });
  await waitForFunds(wallet.vault, VAULT_MINIMUM_LAMPORTS, hooks.signal);
}

/// `skipped` with `failure: null` when the wallet could not try: it signs no transactions, or holds
/// too little devnet SOL.
type WalletFunding = { kind: "funded" } | { kind: "skipped"; failure: string | null };

export async function fundFromWallet(
  owner: OwnerSigner,
  wallet: VectorWallet,
  hooks: Pick<SetupHooks, "onNeedsFunds">
): Promise<WalletFunding> {
  if (owner.signOwnTransaction === null) return { kind: "skipped", failure: null };

  const held = BigInt(await lamports(owner.address));
  if (held < VAULT_FLOAT_LAMPORTS + WALLET_RESERVE_LAMPORTS)
    return { kind: "skipped", failure: null };

  hooks.onNeedsFunds({ kind: "wallet", lamports: VAULT_FLOAT_LAMPORTS });

  try {
    await sendFromWallet(owner, [transfer(owner.address, wallet.vault, VAULT_FLOAT_LAMPORTS)]);

    return { kind: "funded" };
  } catch (error) {
    return { kind: "skipped", failure: describeUnknown(error) };
  }
}

/// Waits until `address` holds at least `minimum` lamports. Aborting `signal` stops the wait.
async function waitForFunds(address: string, minimum: bigint, signal: AbortSignal): Promise<void> {
  while (BigInt(await lamports(address)) < minimum) await sleep(FUNDS_POLL_MS, signal);
}

/// The session acting as `wallet`, which the owner selected among its accounts. The record lets the
/// account start without a choice the next time.
export function actingAs(session: Session, wallet: VectorWallet): Session {
  recordWallet(session.owner.address, wallet.address);
  rememberActiveWallet(session.owner.address, wallet.address);

  return { ...session, wallet };
}

/// Creates a scope with `rules` and opens the next account of the owner. The scope's authority is the
/// new account, so the account changes the scope later. The owner's wallet signs and pays each
/// transaction. The new account joins the scope `follows` with its first text.
export async function openScopedWallet(
  session: Session,
  rules: readonly string[],
  guardLamports: string | null
): Promise<{ session: Session; follows: string }> {
  const { owner } = session;
  if (session.postQuantum !== undefined)
    return fail({ kind: "wallet", reason: "A scope of an ML-DSA-44 owner is not supported yet." });

  await requireOwnerFunds(owner, SCOPED_WALLET_LAMPORTS);

  const scopeIndex = await unusedScopeIndex(owner.address);
  const { wallet, follows, messages } = await createScopedWallet(owner.address, {
    scopeIndex,
    walletIndex: nextOwnIndex(session.wallets),
    rules,
    guardLamports,
  });
  for (const message of messages) await sendCompiledFromWallet(owner, message);

  recordWallet(owner.address, wallet.address);
  rememberActiveWallet(owner.address, wallet.address);

  return { session: { owner, wallet, wallets: [...session.wallets, wallet] }, follows };
}
