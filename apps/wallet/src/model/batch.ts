// What a batch's page offers the vault, and how it says which transactions a step covers.

import type { BatchProgress, MultisigAccount, Proposal, ProposalReading } from "@/data";
import { proposalVotes, type Vote } from "@/model/votes";

/// Closing the review starts it again at the first transaction.
export type BatchAction = Vote | "closeReview";

export type BatchProposal = Proposal & { batch: BatchProgress };

/// One stored transaction, whose number starts at 1. `null` stands for a read without an answer yet.
export interface BatchTransaction {
  number: number;
  reading: ProposalReading | null;
}

export const isDescribed = (transaction: BatchTransaction | undefined): boolean =>
  transaction?.reading?.kind === "described";

/// The actions that the batch's state and `transactions` allow. The page offers an approval only
/// while it shows what every transaction does, and an execution only when it shows what the next one
/// does. A recorded review can be false, so the member can always start it again.
export function batchActions(
  proposal: BatchProposal,
  multisig: MultisigAccount,
  vault: string,
  transactions: readonly BatchTransaction[]
): BatchAction[] {
  const { size, reviewed, nextExecution } = proposal.batch;
  const votes = proposalVotes(proposal, multisig, vault).filter((vote) => {
    switch (vote) {
      case "approve":
        return (
          transactions.length === size &&
          transactions.every(isDescribed) &&
          reviewed !== null &&
          reviewed < size
        );
      case "execute":
        return isDescribed(transactions.find(({ number }) => number === nextExecution));
      case "reject":
      case "cancel":
        return true;
      default:
        return vote satisfies never;
    }
  });

  return reviewed !== null && reviewed > 0 ? [...votes, "closeReview"] : votes;
}

/// Why the page offers no approval or no execution that the votes allow, if it has a reason.
export function withheldReason(
  proposal: BatchProposal,
  multisig: MultisigAccount,
  vault: string,
  transactions: readonly BatchTransaction[]
): string | null {
  const { size, reviewed, nextExecution } = proposal.batch;
  const votes = proposalVotes(proposal, multisig, vault);
  if (!votes.includes("approve") && !votes.includes("execute")) return null;
  if (transactions.some(({ reading }) => reading === null)) return "Reading every transaction…";

  if (votes.includes("approve")) {
    if (size === 0) return "The batch holds no transaction, so there is nothing to approve.";
    if (!transactions.every(isDescribed))
      return "You cannot approve this batch, because the wallet cannot show what every transaction does.";
    if (reviewed !== null && reviewed >= size)
      return "Devnet records that you reviewed every transaction, but it holds no approval from you. Start the review again to approve.";

    return null;
  }

  return isDescribed(transactions.find(({ number }) => number === nextExecution))
    ? null
    : "You cannot execute the next transaction, because the wallet cannot show what it does.";
}

/// How far the member's review or the execution is.
export function batchProgressWords(status: string, batch: BatchProgress): string {
  const { size, reviewed, nextExecution } = batch;
  if (status === "draft") return "It takes no votes until its creator opens it for votes.";
  if (status === "approved")
    return nextExecution === null
      ? "Every transaction ran."
      : `Transaction ${nextExecution} of ${size} runs next.`;
  if (reviewed === null) return "Your review progress did not read.";

  return reviewed === 0
    ? "You have no review in progress."
    : `Your recorded review covers ${reviewed} of ${size}.`;
}

/// "transaction 7", or "transactions 7 to 8".
export const rangeWords = (first: number, last: number): string =>
  first === last ? `transaction ${first}` : `transactions ${first} to ${last}`;

export interface ApprovalPart {
  first: number;
  last: number;
  size: number;
  castsVote: boolean;
}

export function approvalLead(part: ApprovalPart): string {
  const { first, last, size, castsVote } = part;
  const stated = rangeWords(first, last);
  if (!castsVote)
    return `You sign this text. It records your review of ${stated} of ${size} and casts no vote. ${size - last} more to review after it.`;

  if (first === 1)
    return `You sign this text. It states ${stated} of ${size} and casts your approval of the whole batch.`;

  return `You sign this text. It states ${stated} of ${size} and casts your approval of the whole batch. Your recorded review covers ${rangeWords(1, first - 1)}. A program that you signed for before can write a false record, so check every transaction in the list below before you sign.`;
}

export function executionLead(number: number, size: number): string {
  const after = size - number;
  const rest = after === 0 ? "It is the last one." : `${after} more to execute after it.`;

  return `You sign this text. It executes transaction ${number} of ${size}. ${rest}`;
}
