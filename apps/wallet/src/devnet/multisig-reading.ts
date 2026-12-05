// A multisig as the wallet shows it: its members, its threshold, what its vault holds, and its open
// proposals, each named by what it does. The offered `multisig.state` and `multisig.proposals`
// reads read the multisig, so the page decodes no account of the multisig program.

import { z } from "zod";

import type { MultisigAccount, Proposal } from "@/data";
import { fail } from "@/devnet/errors";
import { tokenBalances } from "@/devnet/holdings";
import { storedDescription } from "@/devnet/proposal-names";
import {
  applyingImplementation,
  listRead,
  type OfferedRead,
  offeredRead,
  type ReadOutputs,
  readImplementation,
  runRead,
  text,
  textList,
} from "@/devnet/reads";
import { LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { tokenNames } from "@/devnet/token-names";
import { NOTHING_OFFERED, type Offered } from "@/model/offered";
import { type Holding, SOL } from "@/tokens";

export type MultisigReading = Omit<MultisigAccount, "name">;

interface MultisigReads {
  state: OfferedRead;
  proposals: OfferedRead;
}

function multisigReads(offered: Offered | null): MultisigReads {
  const state = offeredRead(offered, "multisig.state");
  const proposals = listRead(offered, "proposal");
  if (state === null || proposals === null)
    return fail({ kind: "notOnDevnet", reason: "the registry offers no multisig reads" });

  return { state, proposals };
}

async function vaultHoldings(vault: string, offered: Offered | null): Promise<Holding[]> {
  const [held, balances] = await Promise.all([lamports(vault), tokenBalances(vault)]);
  const names = await tokenNames(
    offered ?? NOTHING_OFFERED,
    balances.map((balance) => balance.mint),
    vault
  );
  const tokens = balances.map((balance) => ({
    ...names.info(balance.mint, balance.decimals),
    amount: balance.amount,
    units: balance.units.toString(),
  }));
  const sol = { ...SOL, amount: held / LAMPORTS_PER_SOL, units: String(held) };

  return [sol, ...tokens];
}

const ProposalList = z
  .object({
    indexes: z.array(z.string().regex(/^\d+$/)),
    statuses: z.array(z.string()),
    approvalCounts: z.array(z.string().regex(/^\d+$/)),
    approvers: z.array(z.string()),
    transactions: z.array(z.string()),
    changes: z.array(z.string()),
  })
  .refine(
    (list) =>
      [list.statuses, list.approvalCounts, list.transactions, list.changes].every(
        (column) => column.length === list.indexes.length
      ),
    "the proposal list's outputs differ in length"
  );

/// The open proposals. A proposal that changes the multisig states the change in words. Any other
/// proposal stores a transaction, which the intent that it holds names.
function proposalsOf(
  address: string,
  outputs: ReadOutputs,
  offered: Offered | null,
  payer: string
): Promise<Proposal[]> {
  const list = ProposalList.parse(outputs);
  const counts = list.approvalCounts.map(Number);
  const approvalsAt = (at: number) => {
    const first = counts.slice(0, at).reduce((sum, count) => sum + count, 0);
    return list.approvers.slice(first, first + (counts[at] ?? 0));
  };

  return Promise.all(
    list.indexes.map(async (index, at) => {
      const change = list.changes[at] ?? "";
      const description =
        change === ""
          ? await storedDescription(
              address,
              BigInt(index),
              list.transactions[at] ?? "",
              offered,
              payer
            )
          : change;

      return {
        index: Number(index),
        transaction: list.transactions[at] ?? "",
        description,
        approvals: approvalsAt(at),
      };
    })
  );
}

/// The multisig at `address`. `payer` is any address, because a read pays nothing.
export async function readMultisig(
  address: string,
  offered: Offered | null,
  payer: string
): Promise<MultisigReading> {
  const reads = multisigReads(offered);
  const inputs = { multisig: address };
  const [stateImplementation, proposalsImplementation] = await Promise.all([
    readImplementation(reads.state, inputs, payer),
    readImplementation(reads.proposals, inputs, payer),
  ]);
  const [state, proposals] = await Promise.all([
    runRead(reads.state, stateImplementation, inputs),
    runRead(reads.proposals, proposalsImplementation, inputs),
  ]);
  const vault = text(state, "vault");
  const [holdings, open] = await Promise.all([
    vaultHoldings(vault, offered),
    proposalsOf(address, proposals, offered, payer),
  ]);

  return {
    address,
    vault,
    members: textList(state, "members"),
    threshold: Number(text(state, "threshold")),
    holdings,
    proposals: open,
  };
}

/// The multisig at `address`, or `null` when no implementation of `multisig.state` applies to it.
export async function findMultisig(address: string, offered: Offered | null, payer: string) {
  const applying = await applyingImplementation(
    multisigReads(offered).state,
    { multisig: address },
    payer
  );

  return applying === null ? null : readMultisig(address, offered, payer);
}
