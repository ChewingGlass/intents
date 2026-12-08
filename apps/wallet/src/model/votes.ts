// The votes that a proposal row offers the vault, from what the page reads of the multisig. A vote is
// each offered action whose verb starts with its word, so the registry names every action that a
// button starts. Where two such actions fit one proposal, each button says its whole verb.

import { capitalized } from "@sdp/intents-command/model/inputs";
import type { RowAction } from "@sdp/intents-command/row-actions";

import type { MultisigAccount, Proposal } from "@/data";

const VOTES = ["approve", "reject", "execute"] as const;

export type Vote = (typeof VOTES)[number];

/// Approve and reject while the proposal is active and the vault has voted neither way. Execute once
/// the proposal is approved and its time lock has passed. Each needs the vault's permission. A read
/// that does not report rejections and time locks leaves only the approvals to decide.
export function proposalVotes(
  proposal: Proposal,
  multisig: MultisigAccount,
  vault: string
): Vote[] {
  const { voting } = proposal;
  const known = voting.kind === "known";
  const rejected = known && voting.rejected.includes(vault);
  const unlocked = known ? voting.executable : proposal.approvals.length >= multisig.threshold;

  const votes =
    proposal.status === "active" &&
    !proposal.approvals.includes(vault) &&
    !rejected &&
    multisig.voters.includes(vault);
  const executes = proposal.status === "approved" && unlocked && multisig.executors.includes(vault);

  return [
    ...(votes ? (["approve", "reject"] as const) : []),
    ...(executes ? ["execute" as const] : []),
  ];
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
