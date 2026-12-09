// A connected session: the owner's wallet, and the owner's bunker with the relay that sends its
// texts. The page holds no key. Kora pays each network fee, and the vault pays the relay's fee and
// the rent of what a text creates, so setup puts a little SOL in the vault.

import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import {
  openFromWallet,
  openThroughRelay,
  type RelayedBunker,
  servedBunker,
} from "@/devnet/bunker";
import { type CreateKey, forgetCreateKey, keptCreateKey } from "@/devnet/create-key";
import { describeUnknown, fail } from "@/devnet/errors";
import { forgetKeyPair } from "@/devnet/kept-keys";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";
import type { OwnerSigner } from "@/devnet/owner";
import { lamports, sleep } from "@/devnet/rpc";
import { bunkerAddresses, ownedBunkers } from "@/devnet/verifier";

export interface Session {
  owner: OwnerSigner;
  bunker: RelayedBunker;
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
/// What the owner's wallet keeps beside the float: the network fee, at most the rent of the bunker,
/// its wallet lookup and the vault's book, and the rent-exempt minimum of an account with no data.
const WALLET_RESERVE_LAMPORTS = 5_000n + 7_000_000n + 890_880n;
const FUNDS_POLL_MS = 3000;
/// The key of the page's former fee payer. Kora pays every fee now.
const FORMER_FEE_PAYER = "fee-payer";

/// The first bunker that the owner's key account lists, or a bunker at the address of a new create
/// key, which the session opens.
async function bunkerToStart(
  owner: OwnerSigner
): Promise<{ served: RelayedBunker; createKey: CreateKey | null }> {
  const [owned] = await ownedBunkers(owner.address, owner.kind);
  if (owned !== undefined) return { served: await servedBunker(owned.bunker), createKey: null };

  const createKey = await keptCreateKey(owner.address);
  const { bunker } = await bunkerAddresses({ createKey: createKey.address });

  return { served: await servedBunker(bunker), createKey };
}

/// The wallet plugin connects the owner before this runs, so the first step is already done. Only
/// onboarding registers an ML-DSA-44 key. Without its key account, the verifier reads the owner as
/// Ed25519 and refuses every signature.
export async function startSession(owner: OwnerSigner, hooks: SetupHooks): Promise<Session> {
  void forgetKeyPair(FORMER_FEE_PAYER);

  if (owner.kind === OWNER_ML_DSA_44 && !(await mlDsa44KeyRegistered(owner.address))) {
    fail({
      kind: "wallet",
      reason: `${owner.wallet.name} has no registered key on devnet. Restore it from its 24 words to register the key and open its bunker.`,
    });
  }

  hooks.onStep(1);
  const { served, createKey } = await bunkerToStart(owner);
  if (createKey === null) {
    await forgetCreateKey(owner.address);

    return { owner, bunker: await fundOpenBunker(owner, served, hooks) };
  }

  const opened = await openNewBunker(owner, served, createKey, hooks);
  await forgetCreateKey(owner.address);

  return { owner, bunker: await fundOpenBunker(owner, opened, hooks) };
}

/// Opens the bunker of `createKey` before anything is deposited: the vault's address shows only
/// once the open has landed, because the key that signed the open could open the bunker for another
/// owner. The owner's wallet opens and funds in one approval when it can, and otherwise the relay
/// opens.
async function openNewBunker(
  owner: OwnerSigner,
  bunker: RelayedBunker,
  createKey: CreateKey,
  hooks: SetupHooks
): Promise<RelayedBunker> {
  const fromWallet = await fundFromWallet(owner, bunker, createKey, hooks);
  if (fromWallet.kind === "funded") return fromWallet.bunker;

  hooks.onStep(2);
  const current = await servedBunker(bunker.bunker);

  return current.opened ? current : openThroughRelay(owner, createKey);
}

/// Funds the vault of a bunker that is open: from the owner's wallet when it can, and otherwise at
/// the faucet.
async function fundOpenBunker(
  owner: OwnerSigner,
  bunker: RelayedBunker,
  hooks: SetupHooks
): Promise<RelayedBunker> {
  if (BigInt(await lamports(bunker.vault)) >= VAULT_MINIMUM_LAMPORTS) return bunker;

  const fromWallet = await fundFromWallet(owner, bunker, null, hooks);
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
  owner: OwnerSigner,
  bunker: RelayedBunker,
  createKey: CreateKey | null,
  hooks: SetupHooks
): Promise<WalletFunding> {
  if (owner.signOwnTransaction === null) return { kind: "skipped", failure: null };

  const held = BigInt(await lamports(owner.address));
  if (held < VAULT_FLOAT_LAMPORTS + WALLET_RESERVE_LAMPORTS)
    return { kind: "skipped", failure: null };

  hooks.onNeedsFunds({ kind: "wallet", lamports: VAULT_FLOAT_LAMPORTS });

  try {
    return {
      kind: "funded",
      bunker: await openFromWallet(owner, bunker, VAULT_FLOAT_LAMPORTS, createKey),
    };
  } catch (error) {
    return { kind: "skipped", failure: describeUnknown(error) };
  }
}

/// Waits until `address` holds at least `minimum` lamports. Aborting `signal` stops the wait.
async function waitForFunds(address: string, minimum: bigint, signal: AbortSignal): Promise<void> {
  while (BigInt(await lamports(address)) < minimum) await sleep(FUNDS_POLL_MS, signal);
}
