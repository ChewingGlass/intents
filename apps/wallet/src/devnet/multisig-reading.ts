// A Squads v4 multisig as the wallet shows it, read from devnet: its members, its threshold, what
// vault 0 holds, and its open proposals, each named by what it does.

import { z } from "zod";
import type { MultisigAccount, Proposal, ProposalEffect } from "@/data";
import { fail } from "@/devnet/errors";
import { solBalance, tokenBalances } from "@/devnet/holdings";
import { storedEffect } from "@/devnet/proposal-names";
import { AccountData, rpc, sleep } from "@/devnet/rpc";
import { proposalAddress, transactionAddress, vaultAddress } from "@/devnet/squads";
import {
  type ConfigChange,
  decodeConfigChanges,
  decodeMultisig,
  decodeProposal,
  kindOf,
  type MultisigState,
  type ProposalState,
  type RawAccount,
} from "@/devnet/squads-accounts";
import { tokenInfo } from "@/devnet/vault";
import { type Holding, TOKENS } from "@/tokens";

/// The most recent transactions that the page reads for open proposals.
const RECENT_TRANSACTIONS = 20n;

export type MultisigReading = Omit<MultisigAccount, "name">;

const Accounts = z.object({ value: z.array(AccountData) });

async function accounts(addresses: string[]): Promise<(RawAccount | null)[]> {
  const { value } = await rpc(
    "getMultipleAccounts",
    [addresses, { encoding: "base64", commitment: "confirmed" }],
    Accounts
  );
  return value;
}

/// The multisig's state, or `null` when the address holds no Squads multisig.
export async function multisigState(address: string): Promise<MultisigState | null> {
  const [account = null] = await accounts([address]);
  return kindOf(account) === "multisig" && account !== null ? decodeMultisig(account) : null;
}

async function vaultHoldings(vault: string): Promise<Holding[]> {
  const [sol, balances] = await Promise.all([solBalance(vault), tokenBalances(vault)]);
  const tokens = balances.map((balance) => ({
    ...tokenInfo(balance.mint, balance.decimals, new Map()),
    amount: balance.amount,
  }));

  return [{ ...TOKENS.SOL, amount: sol }, ...tokens];
}

function changeText(change: ConfigChange): string {
  switch (change.kind) {
    case "addMember":
      return `add ${change.member} as a member`;
    case "removeMember":
      return `remove ${change.member}`;
    case "threshold":
      return `need ${change.threshold} approvals`;
    case "timeLock":
      return `wait ${change.seconds} seconds before execution`;
    case "other":
      return "change a spending limit or the rent collector";
  }
}

function configEffect(changes: ConfigChange[]): ProposalEffect {
  const [first] = changes;
  if (changes.length === 1 && first?.kind === "addMember")
    return { kind: "addMember", member: first.member };

  return { kind: "described", text: changes.map(changeText).join(", then ") };
}

interface Stored {
  index: bigint;
  transaction: string;
  proposal: ProposalState;
  account: RawAccount;
  kind: "vault" | "config";
}

async function proposalOf(
  address: string,
  stored: Stored,
  context: { vault: string; feePayer: string }
): Promise<Proposal> {
  const effect: ProposalEffect =
    stored.kind === "config"
      ? configEffect(decodeConfigChanges(stored.account))
      : await storedEffect(address, stored.index, stored.transaction, {
          vault: context.vault,
          book: [],
          multisigs: [],
          holdings: [],
        });

  return {
    index: Number(stored.index),
    stored: stored.kind,
    effect,
    approvals: stored.proposal.approved,
  };
}

/// The open proposals among the recent transactions: active or approved, and not stale. A later
/// config change makes earlier proposals stale, but Squads still executes an approved vault
/// transaction that went stale, so the page lists it.
async function openStored(address: string, state: MultisigState): Promise<Stored[]> {
  const recent = state.transactionIndex - RECENT_TRANSACTIONS;
  const after = recent > 0n ? recent : 0n;
  const slots = await Promise.all(
    Array.from({ length: Number(state.transactionIndex - after) }, async (_, offset) => {
      const index = after + 1n + BigInt(offset);
      const [proposal, transaction] = await Promise.all([
        proposalAddress(address, index),
        transactionAddress(address, index),
      ]);
      return { index, proposal, transaction };
    })
  );
  const read = await accounts(slots.flatMap((slot) => [slot.proposal, slot.transaction]));

  return slots.flatMap((slot, at) => {
    const proposal = read[2 * at] ?? null;
    const account = read[2 * at + 1] ?? null;
    const kind = kindOf(account);
    if (proposal === null || kindOf(proposal) !== "proposal" || account === null) return [];
    if (kind !== "vaultTransaction" && kind !== "configTransaction") return [];

    const decoded = decodeProposal(proposal);
    const stale = slot.index <= state.staleTransactionIndex;
    const open = stale
      ? decoded.status === "approved" && kind === "vaultTransaction"
      : decoded.status === "active" || decoded.status === "approved";
    if (!open) return [];

    return [
      {
        index: slot.index,
        transaction: slot.transaction,
        proposal: decoded,
        account,
        kind: kind === "configTransaction" ? "config" : "vault",
      },
    ];
  });
}

/// The multisig at `address`, or `null` when it holds no Squads multisig. `vault` is the bunker's
/// vault, which votes first when it can.
export async function readMultisig(
  address: string,
  vault: string,
  feePayer: string
): Promise<MultisigReading | null> {
  const state = await multisigState(address);
  if (state === null) return null;

  const multisigVault = await vaultAddress(address);
  const [holdings, stored] = await Promise.all([
    vaultHoldings(multisigVault),
    openStored(address, state),
  ]);
  const proposals = await Promise.all(
    stored.map((entry) => proposalOf(address, entry, { vault, feePayer }))
  );

  return {
    address,
    vault: multisigVault,
    members: state.members.map((member) => member.address),
    threshold: state.threshold,
    holdings,
    proposals,
  };
}

const NEW_MULTISIG_ATTEMPTS = 5;
const NEW_MULTISIG_WAIT_MS = 1500;

/// A multisig that a confirmed transaction just created. A node behind the one that confirmed it
/// answers that it holds no multisig yet, so the page asks again.
export async function readNewMultisig(
  address: string,
  vault: string,
  feePayer: string
): Promise<MultisigReading> {
  for (let attempt = 0; attempt < NEW_MULTISIG_ATTEMPTS; attempt++) {
    const read = await readMultisig(address, vault, feePayer);
    if (read !== null) return read;

    await sleep(NEW_MULTISIG_WAIT_MS);
  }

  return fail({ kind: "notOnDevnet", reason: `The new multisig ${address} has not appeared yet.` });
}
