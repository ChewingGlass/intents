// A Squads v4 multisig as the wallet shows it, read from devnet: its members, its threshold, what
// vault 0 holds, and its open proposals, each named by what it does.

import type { MultisigAccount, Proposal } from "@/data";
import { tokenBalances } from "@/devnet/holdings";
import { storedDescription } from "@/devnet/proposal-names";
import { lamports, multipleAccounts, type RawAccount } from "@/devnet/rpc";
import { proposalAddress, transactionAddress, vaultAddress } from "@/devnet/squads";
import {
  type ConfigChange,
  decodeConfigChanges,
  decodeMultisig,
  decodeProposal,
  kindOf,
  type MultisigState,
  type ProposalState,
} from "@/devnet/squads-accounts";
import { tokenInfo } from "@/devnet/vault";
import { type Holding, TOKENS } from "@/tokens";

/// The most recent transactions that the page reads for open proposals.
const RECENT_TRANSACTIONS = 20n;

export type MultisigReading = Omit<MultisigAccount, "name">;

/// The multisig's state, or `null` when the address holds no Squads multisig.
export async function multisigState(address: string): Promise<MultisigState | null> {
  const [account = null] = await multipleAccounts([address]);
  return kindOf(account) === "multisig" && account !== null ? decodeMultisig(account) : null;
}

async function vaultHoldings(vault: string): Promise<Holding[]> {
  const [held, balances] = await Promise.all([lamports(vault), tokenBalances(vault)]);
  const tokens = balances.map((balance) => ({
    ...tokenInfo(balance.mint, balance.decimals, new Map()),
    amount: balance.amount,
    units: balance.units.toString(),
  }));
  const sol = { ...TOKENS.SOL, amount: held / 10 ** TOKENS.SOL.decimals, units: String(held) };

  return [sol, ...tokens];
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

function configDescription(changes: ConfigChange[]): string {
  return changes.map(changeText).join(", then ");
}

interface Stored {
  index: bigint;
  transaction: string;
  proposal: ProposalState;
  account: RawAccount;
  kind: "vault" | "config";
}

async function proposalOf(address: string, stored: Stored): Promise<Proposal> {
  const description =
    stored.kind === "config"
      ? configDescription(decodeConfigChanges(stored.account))
      : await storedDescription(address, stored.index, stored.transaction);

  return {
    index: Number(stored.index),
    stored: stored.kind,
    description,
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
  const read = await multipleAccounts(slots.flatMap((slot) => [slot.proposal, slot.transaction]));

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

/// The multisig at `address`, or `null` when it holds no Squads multisig.
export async function readMultisig(address: string): Promise<MultisigReading | null> {
  const state = await multisigState(address);
  if (state === null) return null;

  const multisigVault = await vaultAddress(address);
  const [holdings, stored] = await Promise.all([
    vaultHoldings(multisigVault),
    openStored(address, state),
  ]);
  const proposals = await Promise.all(stored.map((entry) => proposalOf(address, entry)));

  return {
    address,
    vault: multisigVault,
    members: state.members.map((member) => member.address),
    threshold: state.threshold,
    holdings,
    proposals,
  };
}
