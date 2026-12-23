// The votes that a proposal row offers the vault, from what the page reads of the multisig. A vote is
// each offered action whose verb starts with its word, so the registry names every action that a
// button starts. Where two such actions fit one proposal, each button says its whole verb.

import { capitalized } from "@intents/command/model/inputs";
import type { RowAction } from "@intents/command/row-actions";

import type { MultisigAccount, Proposal } from "@/data";

const VOTES = ["approve", "reject", "cancel", "execute"] as const;

export type Vote = (typeof VOTES)[number];

/// The votes that Squads takes from the vault. An active proposal takes an approval and a
/// rejection, each of which replaces the vault's other vote. An approved proposal takes an
/// execution once its time lock has passed, and a cancellation. A draft takes none. A vote needs the
/// vault's permission, and Squads refuses a repeated one. A read that does not report the votes against
/// a proposal and its time lock leaves only the approvals to decide. A proposal that the page cannot
/// describe takes no approval or execution. A rejection and a cancellation do not read its
/// transaction, so the page still offers them.
export function proposalVotes(
  proposal: Proposal,
  multisig: MultisigAccount,
  vault: string
): Vote[] {
  const { voting } = proposal;
  const known = voting.kind === "known";
  const voter = multisig.voters.includes(vault);
  const active = proposal.status === "active";
  const approved = proposal.status === "approved";
  const unlocked = known ? voting.executable : proposal.approvals.length >= multisig.threshold;
  const described = proposal.reading.kind === "described";

  const approves = active && voter && described && !proposal.approvals.includes(vault);
  const rejects = active && voter && !(known && voting.rejected.includes(vault));
  const executes = approved && unlocked && described && multisig.executors.includes(vault);
  const cancels = approved && voter && !(known && voting.cancelled.includes(vault));

  return [
    ...(approves ? ["approve" as const] : []),
    ...(rejects ? ["reject" as const] : []),
    ...(executes ? ["execute" as const] : []),
    ...(cancels ? ["cancel" as const] : []),
  ];
}

/// Whether the proposal waits on the vault: the vault can execute it, or it is active and the
/// vault has voted neither way. A vote that only changes the vault's earlier vote does not count.
export function waitsOnVault(
  proposal: Proposal,
  multisig: MultisigAccount,
  vault: string
): boolean {
  const votes = proposalVotes(proposal, multisig, vault);

  return votes.includes("execute") || (votes.includes("approve") && votes.includes("reject"));
}

/// The vote whose word starts the action's verb, if any.
export function voteOf(offered: RowAction): Vote | undefined {
  const [first] = offered.action.phrase.verb.toLowerCase().split(" ");
  return VOTES.find((vote) => vote === first);
}

export interface VoteButton {
  vote: Vote;
  label: string;
  offered: RowAction;
}

/// One button for each action of `votes`, in the order of the votes.
export function voteButtons(offered: readonly RowAction[], votes: readonly Vote[]): VoteButton[] {
  return votes.flatMap((vote) => {
    const actions = offered.filter((candidate) => voteOf(candidate) === vote);
    return actions.map((action) => ({
      vote,
      label: capitalized(actions.length > 1 ? action.action.phrase.verb : vote),
      offered: action,
    }));
  });
}
