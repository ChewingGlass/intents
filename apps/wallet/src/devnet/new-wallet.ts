// A new wallet and the scope that it starts under. The default choice opens the wallet with its own
// scope, which holds the registry's default entries. A custom choice opens it the same way, waits
// for the scope to land, and has the owner sign one text that widens and narrows the entries. An
// existing choice opens the wallet under a shared scope that someone else governs.

import { fromBase58, toBase64 } from "@sdp/intents-client/encoding";
import { ownScopeEditPlan, scopeEntryChanges } from "@sdp/intents-client/own-scope";
import { fail } from "@/devnet/errors";
import { planIntents, run, signPlanned } from "@/devnet/intent";
import { v1Message } from "@/devnet/message";
import type { OwnerSigner } from "@/devnet/owner";
import { landAsPayer, type PostQuantumAccess } from "@/devnet/payer";
import { lamports, latestBlockhash, rentExemption, sleep } from "@/devnet/rpc";
import { ENTRY_LENGTH, readScope } from "@/devnet/scope";
import { entryRefusal } from "@/devnet/scope-entries";
import {
  accountToStart,
  findWallets,
  openFirstWallet,
  openWallet,
  type Session,
} from "@/devnet/session";
import { sendFromWallet, transfer } from "@/devnet/transfer";
import type { VectorWallet } from "@/devnet/vector";
import { chooseScope, recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";

export type NewWalletScope =
  | { kind: "default" }
  | { kind: "custom"; entries: readonly string[] }
  | { kind: "existing"; address: string };

export const DEFAULT_WALLET_SCOPE: NewWalletScope = { kind: "default" };

/// What the vault keeps beside the entry rent: the fees of the scope plan.
const PLAN_FEE_LAMPORTS = 5_000_000n;
const SCOPE_READ_ATTEMPTS = 20;
const SCOPE_READ_MS = 1500;

/// Opens the account at index 0 under `choice`, and returns the session that acts as it. A custom
/// choice that fails after the wallet landed resumes on the next call: the plan holds only the
/// entries that the scope still lacks.
export async function openFirstWalletUnder(
  owner: OwnerSigner,
  choice: NewWalletScope,
  access?: PostQuantumAccess,
  existing: VectorWallet | null = null
): Promise<Session> {
  switch (choice.kind) {
    case "default":
      return sessionOf(owner, existing ?? (await openFirstWallet(owner, access)), access);
    case "existing":
      return sessionOf(
        owner,
        existing ?? (await openShared(owner, choice.address, access)),
        access
      );
    case "custom":
      return openCustom(owner, choice.entries, access, existing);
    default:
      return choice satisfies never;
  }
}

/// Finds the accounts of `owner` and acts as the one to start with. An owner with none gets a first
/// account under the scope that `choose` answers. `choose` hears the account found, so a retry after
/// a failed custom edit can resume it. The vault stays unfunded.
export async function openOrFindWallet(
  owner: OwnerSigner,
  access: PostQuantumAccess | undefined,
  choose: (existing: VectorWallet | null) => Promise<NewWalletScope>
): Promise<Session> {
  const found = await findWallets(owner, access);
  const existing = accountToStart(owner, found);
  const opened = await openFirstWalletUnder(owner, await choose(existing), access, existing);
  rememberActiveWallet(owner.address, opened.wallet.address);

  return { ...opened, wallets: existing === null ? opened.wallets : found };
}

const sessionOf = (
  owner: OwnerSigner,
  wallet: VectorWallet,
  access?: PostQuantumAccess
): Session => ({
  owner,
  wallet,
  wallets: [wallet],
  ...(access === undefined ? {} : { postQuantum: access }),
});

async function openShared(
  owner: OwnerSigner,
  address: string,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  if (fromBase58(address).length !== 32)
    return fail({ kind: "wallet", reason: "A scope address is 32 bytes in base58." });

  const wallet = await openWallet(owner, 0, { kind: "shared", address }, access);
  chooseScope(owner.address, address);
  recordWallet(owner.address, wallet.address);

  return wallet;
}

async function openCustom(
  owner: OwnerSigner,
  entries: readonly string[],
  access: PostQuantumAccess | undefined,
  existing: VectorWallet | null
): Promise<Session> {
  const refusal = entryRefusal(entries);
  if (refusal !== null) return fail({ kind: "wallet", reason: refusal });

  const wallet = existing ?? (await openFirstWallet(owner, access));
  if (wallet.scope.kind !== "own")
    return fail({
      kind: "wallet",
      reason: "Only a wallet with an own scope takes custom entries.",
    });

  const session = sessionOf(owner, wallet, access);
  const current = (await landedScope(wallet.scope.address)).rules.map(({ rule }) => rule);
  const entryRent = await rentExemption(ENTRY_LENGTH);
  const { add } = scopeEntryChanges(current, entries);
  const plan = ownScopeEditPlan({
    systemWallet: wallet.vault,
    scope: wallet.scope.address,
    defaults: current,
    entries,
    payer: access?.payer.address ?? owner.address,
    maxRent: String(BigInt(add.length) * entryRent),
  });
  const [first, ...rest] = plan?.intents ?? [];
  if (first === undefined) return session;

  await fundEntries(session, BigInt(add.length), entryRent);
  const planned = await planIntents([first, ...rest], session, []);
  const signature = await signPlanned(planned, session);
  await run(planned, session, signature, []);

  return session;
}

/// The scope once its account is readable, which can take a few blocks after the wallet lands.
async function landedScope(address: string) {
  for (let attempt = 1; attempt < SCOPE_READ_ATTEMPTS; attempt++) {
    try {
      return await readScope(address);
    } catch {
      await sleep(SCOPE_READ_MS);
    }
  }

  return readScope(address);
}

/// Tops the vault up to the rent of `added` entries and the fees of the plan. The owner's wallet
/// pays, or the payer of an ML-DSA-44 owner.
async function fundEntries(session: Session, added: bigint, entryRent: bigint): Promise<void> {
  const { owner, wallet, postQuantum } = session;
  const needed = added * entryRent + PLAN_FEE_LAMPORTS;
  const missing = needed - BigInt(await lamports(wallet.vault));
  if (missing <= 0n) return;

  if (postQuantum !== undefined) {
    const { payer } = postQuantum;
    const message = v1Message(
      payer.address,
      [transfer(payer.address, wallet.vault, missing)],
      await latestBlockhash()
    );
    await landAsPayer(payer, [toBase64(message)]);

    return;
  }

  if (owner.signOwnTransaction === null)
    return fail({
      kind: "wallet",
      reason: `The vault needs ${missing} lamports for the entries. Send them to ${wallet.vault}, then try again.`,
    });

  await sendFromWallet(owner, [transfer(owner.address, wallet.vault, missing)]);
}
