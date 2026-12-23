import { BOB, VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { proposalVotes, waitsOnVault } from "./votes";

const multisig: MultisigAccount = {
  name: "Ops",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  members: [VAULT, BOB],
  voters: [VAULT, BOB],
  executors: [VAULT, BOB],
  threshold: 2,
  timeLockSeconds: 0,
  holdings: [],
  proposals: [],
  firstListedIndex: "1",
};
const proposal = (status: string, approvals: string[]): Proposal => ({
  index: "3",
  transaction: BOB,
  status,
  description: "send 1 SOL",
  reading: { kind: "described", addresses: [] },
  approvals,
  voting: { kind: "known", rejected: [], cancelled: [], executable: status === "approved" },
  batch: null,
});

const stale = (status: string, approvals: string[]): Proposal => ({
  ...proposal(status, approvals),
  reading: { kind: "stale", reason: "a Squads account has data that the builder cannot read" },
});

const rejectedBy = (voter: string): Proposal => ({
  ...proposal("active", []),
  voting: { kind: "known", rejected: [voter], cancelled: [], executable: false },
  batch: null,
});

describe("proposalVotes", () => {
  it("offers approve and reject on an active proposal that the vault has not voted on", () => {
    expect(proposalVotes(proposal("active", []), multisig, VAULT)).toEqual(["approve", "reject"]);
    expect(proposalVotes(proposal("active", [BOB]), multisig, VAULT)).toEqual([
      "approve",
      "reject",
    ]);
  });

  it("offers reject once the vault approved, which replaces the approval", () => {
    expect(proposalVotes(proposal("active", [VAULT]), multisig, VAULT)).toEqual(["reject"]);
  });

  it("offers approve once the vault rejected, which replaces the rejection", () => {
    expect(proposalVotes(rejectedBy(VAULT), multisig, VAULT)).toEqual(["approve"]);
    expect(proposalVotes(rejectedBy(VAULT), multisig, BOB)).toEqual(["approve", "reject"]);
  });

  it("offers execute and cancel once the approvals reach the threshold", () => {
    expect(proposalVotes(proposal("approved", [VAULT, BOB]), multisig, VAULT)).toEqual([
      "execute",
      "cancel",
    ]);
  });

  it("offers only cancel on an approved proposal until the read reports it as executable", () => {
    const locked: Proposal = {
      ...proposal("approved", [VAULT, BOB]),
      voting: { kind: "known", rejected: [], cancelled: [], executable: false },
      batch: null,
    };

    expect(proposalVotes(locked, multisig, VAULT)).toEqual(["cancel"]);
  });

  it("offers no second cancellation to a vault that voted to cancel", () => {
    const cancelledBy = (voter: string): Proposal => ({
      ...proposal("approved", [VAULT, BOB]),
      voting: { kind: "known", rejected: [], cancelled: [voter], executable: true },
    });

    expect(proposalVotes(cancelledBy(VAULT), multisig, VAULT)).toEqual(["execute"]);
    expect(proposalVotes(cancelledBy(BOB), multisig, VAULT)).toEqual(["execute", "cancel"]);
  });

  it("offers only reject and cancel on a transaction proposed outside the registry", () => {
    const unchecked = (status: string): Proposal => ({
      ...proposal(status, []),
      reading: { kind: "unchecked" },
    });

    expect(proposalVotes(unchecked("active"), multisig, VAULT)).toEqual(["reject"]);
    expect(proposalVotes(unchecked("approved"), multisig, VAULT)).toEqual(["cancel"]);
  });

  it("decides by the approvals alone when an older read reports no rejections or time lock", () => {
    const legacy = (status: string, approvals: string[]): Proposal => ({
      ...proposal(status, approvals),
      voting: { kind: "unknown" },
      batch: null,
    });
    expect(proposalVotes(legacy("active", []), multisig, VAULT)).toEqual(["approve", "reject"]);
    expect(proposalVotes(legacy("active", [VAULT]), multisig, VAULT)).toEqual(["reject"]);
    expect(proposalVotes(legacy("approved", [VAULT, BOB]), multisig, VAULT)).toEqual([
      "execute",
      "cancel",
    ]);
    expect(proposalVotes(legacy("approved", [VAULT]), multisig, VAULT)).toEqual(["cancel"]);
  });

  it("offers nothing on an executed proposal", () => {
    expect(proposalVotes(proposal("executed", [VAULT, BOB]), multisig, VAULT)).toEqual([]);
  });

  it("offers only reject and cancel on a proposal that the page cannot describe", () => {
    const unread: Proposal = {
      ...proposal("approved", [VAULT, BOB]),
      reading: { kind: "unread", reason: "Devnet is limiting requests" },
    };

    expect(proposalVotes(stale("active", []), multisig, VAULT)).toEqual(["reject"]);
    expect(proposalVotes(stale("approved", [VAULT, BOB]), multisig, VAULT)).toEqual(["cancel"]);
    expect(proposalVotes(unread, multisig, VAULT)).toEqual(["cancel"]);
  });

  it("offers only what the vault's permissions allow", () => {
    const watcher = { ...multisig, voters: [BOB], executors: [BOB] };
    expect(proposalVotes(proposal("active", []), watcher, VAULT)).toEqual([]);
    expect(proposalVotes(proposal("approved", [VAULT, BOB]), watcher, VAULT)).toEqual([]);

    const executor = { ...multisig, voters: [BOB] };
    expect(proposalVotes(proposal("approved", [VAULT, BOB]), executor, VAULT)).toEqual(["execute"]);
  });
});

describe("waitsOnVault", () => {
  it("waits on a vault that has not voted or that can execute", () => {
    expect(waitsOnVault(proposal("active", []), multisig, VAULT)).toBe(true);
    expect(waitsOnVault(proposal("approved", [VAULT, BOB]), multisig, VAULT)).toBe(true);
  });

  it("does not wait on a vault whose only votes change or cancel its earlier vote", () => {
    const locked: Proposal = {
      ...proposal("approved", [VAULT, BOB]),
      voting: { kind: "known", rejected: [], cancelled: [], executable: false },
      batch: null,
    };

    expect(waitsOnVault(proposal("active", [VAULT]), multisig, VAULT)).toBe(false);
    expect(waitsOnVault(rejectedBy(VAULT), multisig, VAULT)).toBe(false);
    expect(waitsOnVault(locked, multisig, VAULT)).toBe(false);
  });

  it("does not wait on a vault for a stale proposal, which it cannot execute", () => {
    expect(waitsOnVault(stale("approved", [VAULT, BOB]), multisig, VAULT)).toBe(false);
  });
});
