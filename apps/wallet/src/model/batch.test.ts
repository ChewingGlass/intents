import { describe, expect, it } from "vitest";

import {
  approvalLead,
  type BatchProposal,
  type BatchTransaction,
  batchActions,
  batchProgressWords,
  executionLead,
  withheldReason,
} from "@/model/batch";
import { batchMultisig, batchProposal, batchTransactions, MEMBER } from "@/test/batch";

const STALE = { kind: "stale" as const, reason: "unknown data" };

const actions = (proposal: BatchProposal, transactions: BatchTransaction[]) =>
  batchActions(proposal, batchMultisig([proposal]), MEMBER, transactions);
const withheld = (proposal: BatchProposal, transactions: BatchTransaction[]) =>
  withheldReason(proposal, batchMultisig([proposal]), MEMBER, transactions);

describe("the actions of a batch", () => {
  it("offers an approval once the page shows every transaction", () => {
    expect(actions(batchProposal(), batchTransactions(8))).toEqual(["approve", "reject"]);
    expect(withheld(batchProposal(), batchTransactions(8))).toBeNull();
  });

  it.each([1, 5, 8])("offers no approval while transaction %i does not decode", (number) => {
    const transactions = batchTransactions(8, { [number]: STALE });

    expect(actions(batchProposal(), transactions)).toEqual(["reject"]);
    expect(withheld(batchProposal(), transactions)).toContain("cannot approve");
  });

  it("offers no approval while a transaction is unread or missing", () => {
    expect(actions(batchProposal(), batchTransactions(8, { 3: null }))).toEqual(["reject"]);
    expect(withheld(batchProposal(), batchTransactions(8, { 3: null }))).toContain("Reading");
    expect(actions(batchProposal(), batchTransactions(7))).toEqual(["reject"]);
  });

  it("offers a new review once one is recorded", () => {
    expect(actions(batchProposal({}, { reviewed: 3 }), batchTransactions(8))).toEqual([
      "approve",
      "reject",
      "closeReview",
    ]);
  });

  it("offers only a new review when the record covers a batch without the member's vote", () => {
    const proposal = batchProposal({}, { reviewed: 8 });

    expect(actions(proposal, batchTransactions(8))).toEqual(["reject", "closeReview"]);
    expect(withheld(proposal, batchTransactions(8))).toContain("holds no approval from you");
  });

  it("offers an execution when the page shows the next transaction", () => {
    const proposal = batchProposal({ status: "approved" }, { nextExecution: 4 });

    expect(actions(proposal, batchTransactions(8, { 5: STALE }))).toEqual(["execute", "cancel"]);
    expect(actions(proposal, batchTransactions(8, { 4: STALE }))).toEqual(["cancel"]);
    expect(withheld(proposal, batchTransactions(8, { 4: STALE }))).toContain("cannot execute");
  });
});

describe("the words of a batch", () => {
  it("says what a part records and what remains", () => {
    expect(approvalLead({ first: 1, last: 3, size: 8, castsVote: false })).toBe(
      "You sign this text. It records your review of transactions 1 to 3 of 8 and casts no vote. 5 more to review after it."
    );
  });

  it("asks for a check of every transaction before the vote that relies on the record", () => {
    const lead = approvalLead({ first: 7, last: 8, size: 8, castsVote: true });

    expect(lead).toContain("casts your approval of the whole batch");
    expect(lead).toContain("Your recorded review covers transactions 1 to 6");
    expect(lead).toContain("check every transaction");
    expect(approvalLead({ first: 1, last: 2, size: 2, castsVote: true })).not.toContain("record");
  });

  it("says which transaction runs and how many remain", () => {
    expect(executionLead(4, 8)).toContain("transaction 4 of 8. 4 more to execute");
    expect(executionLead(8, 8)).toContain("It is the last one.");
  });

  it("says how far the review or the execution is", () => {
    const progress = { creator: MEMBER, size: 8, reviewed: 3, nextExecution: 4 };

    expect(batchProgressWords("active", progress)).toBe("Your recorded review covers 3 of 8.");
    expect(batchProgressWords("approved", progress)).toBe("Transaction 4 of 8 runs next.");
  });
});
