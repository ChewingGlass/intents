// A multisig as the wallet shows it: its members, its threshold, what its vault holds, and its open
// proposals, each named by what it does. The offered `multisig.state` and `multisig.proposals`
// reads read the multisig. Their row of a batch has no transactions, so `batch-reading.ts` reads each
// batch by its accounts.

import { fromBase58 } from "@intents/client/encoding";
import type { Holding } from "@intents/command/model/holdings";
import { NOTHING_OFFERED, type Offered } from "@intents/command/model/offered";
import { z } from "zod";

import type { MultisigAccount, Proposal } from "@/data";
import {
  openBatches,
  SQUADS_V4,
  type SquadsSettings,
  squadsData,
  squadsSettings,
} from "@/devnet/batch-reading";
import { utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { tokenBalances } from "@/devnet/holdings";
import { type ProposalNaming, storedNaming } from "@/devnet/proposal-names";
import {
  listRead,
  type OfferedRead,
  offeredRead,
  type ReadOutputs,
  readAny,
  readApplying,
  text,
  textList,
} from "@/devnet/reads";
import { accountInfo, LAMPORTS_PER_SOL, lamports } from "@/devnet/rpc";
import { tokenNames } from "@/devnet/token-names";
import { programAddress } from "@/devnet/verifier";
import { newestFirst } from "@/model/proposal-order";
import { SOL } from "@/tokens";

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
    balances.map((balance) => balance.mint)
  );
  const tokens = balances.map((balance) => ({
    ...names.info(balance.mint, balance.decimals),
    amount: balance.amount,
    units: balance.units.toString(),
  }));
  const sol = { ...SOL, amount: held / LAMPORTS_PER_SOL, units: String(held) };

  return [sol, ...tokens];
}

const Counts = z.array(
  z
    .string()
    .regex(/^\d{1,5}$/)
    .transform(Number)
    .pipe(z.number().max(65535))
);

const U64_MAX = 2n ** 64n - 1n;

/// A `u64` as decimal text, kept as text so an index past 2^53 stays exact.
const ProposalIndex = z
  .string()
  .regex(/^(0|[1-9]\d{0,19})$/)
  .refine((value) => BigInt(value) <= U64_MAX);

const ProposalList = z.object({
  firstIndex: ProposalIndex,
  indexes: z.array(ProposalIndex),
  statuses: z.array(z.enum(["active", "approved", "unknown"])),
  approvalCounts: Counts,
  approvers: z.array(z.string()),
  transactions: z.array(z.string()),
  changes: z.array(z.string()),
});

const VoteState = z.object({
  rejectionCounts: Counts,
  rejecters: z.array(z.string()),
  cancellationCounts: Counts,
  cancellers: z.array(z.string()),
  executable: z.array(z.boolean()),
});

function votersByProposal(counts: readonly number[], voters: readonly string[]): string[][] {
  const grouped = counts.reduce<{ end: number; groups: string[][] }>(
    ({ end, groups }, count) => ({
      end: end + count,
      groups: [...groups, voters.slice(end, end + count)],
    }),
    { end: 0, groups: [] }
  );

  if (grouped.end !== voters.length)
    return fail({ kind: "notOnDevnet", reason: "the proposal list's voter count differs" });

  return grouped.groups;
}

function votingOf(outputs: ReadOutputs, size: number): Proposal["voting"][] {
  if (Object.keys(VoteState.shape).every((name) => outputs[name] === undefined))
    return Array.from({ length: size }, () => ({ kind: "unknown" }));

  const votes = VoteState.parse(outputs);
  if (
    [votes.rejectionCounts, votes.cancellationCounts, votes.executable].some(
      (column) => column.length !== size
    )
  )
    return fail({
      kind: "notOnDevnet",
      reason: "the proposal list's vote outputs differ in length",
    });

  const rejections = votersByProposal(votes.rejectionCounts, votes.rejecters);
  const cancellations = votersByProposal(votes.cancellationCounts, votes.cancellers);

  return votes.executable.map((executable, at) => {
    const rejected = rejections[at];
    const cancelled = cancellations[at];
    if (rejected === undefined || cancelled === undefined)
      return fail({ kind: "notOnDevnet", reason: "the proposal list is missing a vote" });

    return { kind: "known", rejected, cancelled, executable };
  });
}

/// The open proposals. A proposal that states no change in words stores a transaction, which the
/// intent that it holds names. A stored transaction that does not read changes only its own proposal.
function proposalsOf(
  address: string,
  outputs: ReadOutputs,
  offered: Offered | null
): Promise<Proposal[]> {
  const list = ProposalList.parse(outputs);
  const size = list.indexes.length;
  if (
    [list.statuses, list.approvalCounts, list.transactions, list.changes].some(
      (column) => column.length !== size
    )
  )
    return fail({ kind: "notOnDevnet", reason: "the proposal list's outputs differ in length" });

  const approvals = votersByProposal(list.approvalCounts, list.approvers);
  const voting = votingOf(outputs, size);

  return Promise.all(
    list.indexes.map(async (index, at) => {
      const change = list.changes[at];
      const transaction = list.transactions[at];
      const status = list.statuses[at];
      const approved = approvals[at];
      const state = voting[at];
      if (
        change === undefined ||
        transaction === undefined ||
        status === undefined ||
        approved === undefined ||
        state === undefined
      )
        return fail({ kind: "notOnDevnet", reason: "the proposal list is missing an entry" });

      const naming: ProposalNaming =
        change === ""
          ? await storedNaming(address, BigInt(index), transaction, offered)
          : { description: change, reading: { kind: "described", addresses: [] } };

      return {
        index,
        transaction,
        status,
        ...naming,
        approvals: approved,
        voting: state,
        batch: null,
        ...(change === "" ? {} : { configures: true as const }),
      };
    })
  );
}

/// The bits of a member's mask in the `permissions` output of `multisig.state`.
const VOTES = 2;
const EXECUTES = 4;

/// The members whose mask holds `bit`. The masks are in the order of the members.
function membersWith(state: ReadOutputs, bit: number): string[] {
  const masks = textList(state, "permissions").map(Number);
  return textList(state, "members").filter((_, at) => ((masks[at] ?? 0) & bit) !== 0);
}

interface SquadsMultisig {
  vault: string;
  settings: SquadsSettings;
}

async function squadsMultisig(multisig: string): Promise<SquadsMultisig> {
  const data = await squadsData(await accountInfo(multisig), "Multisig");
  if (data === null)
    return fail({ kind: "notOnDevnet", reason: "the account is not a Squads v4 multisig" });

  const vault = await programAddress(SQUADS_V4, [
    utf8("multisig"),
    fromBase58(multisig),
    utf8("vault"),
    Uint8Array.of(0),
  ]);

  return { vault, settings: squadsSettings(data) };
}

/// The multisig at `address`, with the progress of `member` in each open batch.
export async function readMultisig(
  address: string,
  member: string,
  offered: Offered | null
): Promise<MultisigReading> {
  const reads = multisigReads(offered);
  const inputs = { multisig: address };
  const [{ vault, settings }, state, proposals] = await Promise.all([
    squadsMultisig(address),
    readAny(reads.state, inputs),
    readAny(reads.proposals, inputs),
  ]);
  const [holdings, single, batches] = await Promise.all([
    vaultHoldings(vault, offered),
    proposalsOf(address, proposals, offered),
    openBatches({ multisig: address, member, offered }, settings),
  ]);

  const readBatches = new Set(batches.map((batch) => batch.index));
  const others = single.filter((proposal) => !readBatches.has(proposal.index));

  return {
    address,
    vault,
    members: textList(state, "members"),
    voters: membersWith(state, VOTES),
    executors: membersWith(state, EXECUTES),
    threshold: Number(text(state, "threshold")),
    timeLockSeconds: settings.timeLockSeconds,
    holdings,
    proposals: newestFirst([...others, ...batches]),
    firstListedIndex: ProposalIndex.parse(proposals.firstIndex),
  };
}

/// The multisig at `address`, or `null` when no implementation of `multisig.state` applies to it.
export async function findMultisig(address: string, member: string, offered: Offered | null) {
  const applying = await readApplying(multisigReads(offered).state, { multisig: address });

  return applying === null ? null : readMultisig(address, member, offered);
}
