// A new wallet and the scope that it starts under. The default choice opens the wallet with its own
// scope, which holds the registry's default entries. A custom choice opens it the same way, and the
// one text that opens the bunker also widens and narrows the entries. An existing choice opens the
// wallet the same way, and the open text follows a shared scope that someone else governs. A resumed
// choice signs only the edit or the follow.

import { fromBase58, toBase64 } from "@intents/client/encoding";
import { ownScopeEditPlan, scopeEntryChanges } from "@intents/client/own-scope";
import { fail } from "@/devnet/errors";
import { planIntents, run, signPlanned } from "@/devnet/intent";
import { v1Message } from "@/devnet/message";
import { landedRules, openBunker } from "@/devnet/open-bunker";
import type { OwnerSigner } from "@/devnet/owner";
import { landAsPayer, type PostQuantumAccess } from "@/devnet/payer";
import { lamports, latestBlockhash, rentExemption } from "@/devnet/rpc";
import { ENTRY_LENGTH, readScope } from "@/devnet/scope";
import {
  forgetScopeChoice,
  type NewWalletScope,
  pendingScopeChoice,
  rememberScopeChoice,
} from "@/devnet/scope-choice";
import { landScopeAction, planScopeAction } from "@/devnet/scope-edit";
import { entryRefusal } from "@/devnet/scope-entries";
import { accountToStart, findWallets, type Session } from "@/devnet/session";
import { sendFromWallet, transfer } from "@/devnet/transfer";
import type { VectorWallet } from "@/devnet/vector";
import { chooseScope, recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";

export const DEFAULT_WALLET_SCOPE: NewWalletScope = { kind: "default" };

/// What the vault keeps beside the entry rent: the fees of the scope plan.
const PLAN_FEE_LAMPORTS = 5_000_000n;

/// Opens the account at index 0 under `choice`, and returns the session that acts as it. A choice
/// that fails after the wallet landed resumes on the next call: the text holds only what the scope
/// still lacks.
export async function openFirstWalletUnder(
  owner: OwnerSigner,
  choice: NewWalletScope,
  access?: PostQuantumAccess,
  existing: VectorWallet | null = null
): Promise<Session> {
  switch (choice.kind) {
    case "default":
      return sessionOf(owner, existing ?? (await openBunker(owner, { index: 0 }, access)), access);
    case "existing":
      return openShared(owner, choice.address, access, existing);
    case "custom":
      return openCustom(owner, choice.entries, access, existing);
    default:
      return choice satisfies never;
  }
}

/// Finds the accounts of `owner` and acts as the one to start with. An owner with none gets a first
/// account under the scope that `choose` answers. `choose` hears the account found, so a retry after
/// a failure can resume it. A choice that a failure left behind applies in place of the default. The session also lists the accounts that the owner must
/// select. The vault stays unfunded.
export async function openOrFindWallet(
  owner: OwnerSigner,
  access: PostQuantumAccess | undefined,
  choose: (existing: VectorWallet | null) => Promise<NewWalletScope>
): Promise<Session> {
  const found = await findWallets(owner, access);
  const existing = accountToStart(owner, found);
  const chosen = await choose(existing);
  const choice =
    existing !== null && chosen.kind === "default"
      ? (pendingScopeChoice(owner.address) ?? chosen)
      : chosen;

  rememberScopeChoice(owner.address, choice);
  const opened = await openFirstWalletUnder(owner, choice, access, existing);
  forgetScopeChoice(owner.address);
  rememberActiveWallet(owner.address, opened.wallet.address);

  return { ...opened, wallets: existing === null ? [...opened.wallets, ...found] : found };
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
  access: PostQuantumAccess | undefined,
  existing: VectorWallet | null
): Promise<Session> {
  if (fromBase58(address).length !== 32)
    return fail({ kind: "wallet", reason: "A scope address is 32 bytes in base58." });

  const wallet = existing ?? (await openBunker(owner, { index: 0, follows: address }, access));
  const session = sessionOf(owner, wallet, access);
  if (existing !== null && (await readScope(existing.scope.address)).follows !== address) {
    await fundEntries(session, 0n, 0n);
    await landScopeAction(
      session,
      await planScopeAction(session, { edits: [{ kind: "follow", follows: address }] })
    );
  }

  chooseScope(owner.address, address);
  recordWallet(owner.address, wallet.address);

  return session;
}

async function openCustom(
  owner: OwnerSigner,
  entries: readonly string[],
  access: PostQuantumAccess | undefined,
  existing: VectorWallet | null
): Promise<Session> {
  const refusal = entryRefusal(entries);
  if (refusal !== null) return fail({ kind: "wallet", reason: refusal });

  if (existing === null) {
    const created = await openBunker(owner, { index: 0, entries }, access);

    return sessionOf(owner, created, access);
  }

  const wallet = existing;

  const session = sessionOf(owner, wallet, access);
  const current = await landedRules(wallet.scope.address);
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
