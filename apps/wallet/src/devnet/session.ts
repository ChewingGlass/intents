// A connected session: the owner's wallet and the owner's Vector account. The page holds no key.
// The owner's text verifier checks each signed text, Kora pays each network fee, and the vault pays
// the relay's fee and the rent of what a text creates, so setup puts a little SOL in the vault.

import { toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { describeUnknown, fail } from "@/devnet/errors";
import type { OwnerSigner } from "@/devnet/owner";
import {
  keptPayer,
  landAsPayer,
  type PostQuantumAccess,
  requireFunds,
  routeOf,
} from "@/devnet/payer";
import { lamports, sleep } from "@/devnet/rpc";
import { sendCompiledFromWallet, sendFromWallet, transfer } from "@/devnet/transfer";
import {
  createScopedWallet,
  createWallet,
  discoverWallets,
  type IdentityScope,
  OWN_SCOPE,
  type VectorWallet,
} from "@/devnet/vector";
import {
  chooseScope,
  chosenScopes,
  lastActiveWallet,
  recordedWallets,
  recordWallet,
  rememberActiveWallet,
} from "@/devnet/wallet-records";
import { keptPublicKey } from "@/onboarding/owner-key";

export interface Session {
  owner: OwnerSigner;
  /// The Vector account that the pages act as. `wallet.vault` holds the funds.
  wallet: VectorWallet;
  /// Every account of the owner that discovery found, including `wallet`.
  wallets: readonly VectorWallet[];
  /// Set for an ML-DSA-44 owner, whose messages the page's payer signs and lands.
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
const FUNDS_POLL_MS = 3000;

/// The accounts that the owner's key opens with an own scope and in each shared scope that it chose.
export function findWallets(
  owner: OwnerSigner,
  access?: PostQuantumAccess
): Promise<VectorWallet[]> {
  return discoverWallets(
    routeOf(owner, access),
    chosenScopes(owner.address),
    recordedWallets(owner.address)
  );
}

/// The account to act as: the one that the owner used last, then the lowest index with an own scope.
export function accountToStart(
  owner: OwnerSigner,
  wallets: readonly VectorWallet[]
): VectorWallet | null {
  const last = lastActiveWallet(owner.address);

  return (
    wallets.find((wallet) => wallet.address === last) ??
    wallets.find((wallet) => wallet.scope.kind === "own") ??
    wallets[0] ??
    null
  );
}

/// The access of a connected ML-DSA-44 owner: its public key, which the browser kept at enrollment,
/// and the page's payer.
async function postQuantumAccess(owner: OwnerSigner): Promise<PostQuantumAccess> {
  const publicKey = await keptPublicKey(owner.identity);
  if (publicKey === null)
    return fail({
      kind: "wallet",
      reason:
        "This browser kept no public key for the owner. Restore the key from its recovery phrase.",
    });

  return { publicKey: toBase64(publicKey), payer: await keptPayer() };
}

/// The wallet plugin connects the owner before this runs, so the first step is already done.
export async function startSession(owner: OwnerSigner, hooks: SetupHooks): Promise<Session> {
  const access = owner.kind === OWNER_ML_DSA_44 ? await postQuantumAccess(owner) : undefined;

  hooks.onStep(1);
  const found = await findWallets(owner, access);
  const existing = accountToStart(owner, found);
  hooks.onStep(2);
  const opened = existing ?? (await openFirstWallet(owner, access));
  const wallets = existing === null ? [opened] : found;

  await fundVault(owner, opened, hooks);
  rememberActiveWallet(owner.address, opened.address);

  return {
    owner,
    wallet: opened,
    wallets,
    ...(access === undefined ? {} : { postQuantum: access }),
  };
}

/// Opens the account at index 0 with an own scope. The owner's wallet signs and pays the transaction,
/// because the account does not exist yet to pay its own relay fee. An ML-DSA-44 owner's payer does.
export async function openFirstWallet(
  owner: OwnerSigner,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  return openWallet(owner, 0, OWN_SCOPE, access);
}

/// Opens the account at `index` under `scope`, and records it so that discovery lists it.
export async function openWallet(
  owner: OwnerSigner,
  index: number,
  scope: IdentityScope,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  const payer = access === undefined ? owner.address : access.payer.address;
  const { wallet, messages } = await createWallet(routeOf(owner, access), index, scope, payer);

  if (access === undefined) {
    for (const message of messages) await sendCompiledFromWallet(owner, message);
  } else {
    await requireFunds(access.payer, PAYER_MINIMUM_LAMPORTS);
    await landAsPayer(access.payer, messages);
  }

  recordWallet(owner.address, wallet.address);

  return wallet;
}

/// Funds the vault: from the owner's wallet when it can, and otherwise at the faucet.
async function fundVault(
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

async function fundFromWallet(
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

/// The session acting as `wallet`, which the owner has among its accounts.
export function actingAs(session: Session, wallet: VectorWallet): Session {
  rememberActiveWallet(session.owner.address, wallet.address);

  return { ...session, wallet };
}

/// Creates a scope with `rules` and opens the account at index 0 under it. The scope's authority
/// is the new account, so the account changes its own scope later. The owner's wallet signs and
/// pays each transaction.
export async function openScopedWallet(
  session: Session,
  rules: readonly string[],
  guardLamports: string | null
): Promise<Session> {
  const { owner } = session;
  if (session.postQuantum !== undefined)
    return fail({ kind: "wallet", reason: "A scope of an ML-DSA-44 owner is not supported yet." });

  const scopeIndex = chosenScopes(owner.address).length;
  const { wallet, messages } = await createScopedWallet(owner.address, {
    scopeIndex,
    walletIndex: 0,
    rules,
    guardLamports,
  });
  for (const message of messages) await sendCompiledFromWallet(owner, message);

  chooseScope(owner.address, wallet.scope.address);
  recordWallet(owner.address, wallet.address);
  rememberActiveWallet(owner.address, wallet.address);

  return { owner, wallet, wallets: [...session.wallets, wallet] };
}

/// Opens the account at the next free index under `scope`, and funds its vault from the owner's
/// wallet when the wallet can. Returns the session that acts as the new account.
export async function openAnotherWallet(session: Session, scope: IdentityScope): Promise<Session> {
  const { owner } = session;
  const taken = session.wallets.filter((wallet) => sharesScope(wallet, scope));
  const index = Math.max(-1, ...taken.map((wallet) => wallet.index)) + 1;
  const wallet = await openWallet(owner, index, scope, session.postQuantum);
  await fundFromWallet(owner, wallet, { onNeedsFunds: () => undefined });
  rememberActiveWallet(owner.address, wallet.address);

  return { ...session, wallet, wallets: [...session.wallets, wallet] };
}

/// Every wallet with an own scope has its own account, so the own scopes share one index line.
function sharesScope(wallet: VectorWallet, scope: IdentityScope): boolean {
  return scope.kind === "own"
    ? wallet.scope.kind === "own"
    : wallet.scope.kind === "shared" && wallet.scope.address === scope.address;
}
