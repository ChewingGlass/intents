import { BOB, VAULT } from "@sdp/intents-command/test/wallet";
import { describe, expect, it } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { proposalVotes } from "./votes";

const multisig: MultisigAccount = {
  name: "Ops",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  members: [VAULT, BOB],
  voters: [VAULT, BOB],
  executors: [VAULT, BOB],
  threshold: 2,
  holdings: [],
  proposals: [],
};
const proposal = (status: string, approvals: string[]): Proposal => ({
  index: "3",
  transaction: BOB,
  status,
  description: "send 1 SOL",
  addresses: [],
  approvals,
  voting: { kind: "known", rejected: [], executable: status === "approved" },
});

describe("proposalVotes", () => {
  it("offers approve and reject on an active proposal that the vault has not voted on", () => {
    expect(proposalVotes(proposal("active", []), multisig, VAULT)).toEqual(["approve", "reject"]);
    expect(proposalVotes(proposal("active", [BOB]), multisig, VAULT)).toEqual([
      "approve",
      "reject",
    ]);
  });

  it("offers nothing more once the vault approved and the threshold is not met", () => {
    expect(proposalVotes(proposal("active", [VAULT]), multisig, VAULT)).toEqual([]);
  });

  it("offers no vote once the vault rejected", () => {
    const rejected: Proposal = {
      ...proposal("active", []),
      voting: { kind: "known", rejected: [VAULT], executable: false },
    };

    expect(proposalVotes(rejected, multisig, VAULT)).toEqual([]);
    expect(proposalVotes(rejected, multisig, BOB)).toEqual(["approve", "reject"]);
  });

  it("offers execute once the approvals reach the threshold", () => {
    expect(proposalVotes(proposal("approved", [VAULT, BOB]), multisig, VAULT)).toEqual(["execute"]);
  });

  it("keeps an approved proposal locked until the read reports it as executable", () => {
    const locked: Proposal = {
      ...proposal("approved", [VAULT, BOB]),
      voting: { kind: "known", rejected: [], executable: false },
    };

    expect(proposalVotes(locked, multisig, VAULT)).toEqual([]);
  });

  it("decides by the approvals alone when an older read reports no rejections or time lock", () => {
    const legacy = (status: string, approvals: string[]): Proposal => ({
      ...proposal(status, approvals),
      voting: { kind: "unknown" },
    });
    expect(proposalVotes(legacy("active", []), multisig, VAULT)).toEqual(["approve", "reject"]);
    expect(proposalVotes(legacy("approved", [VAULT, BOB]), multisig, VAULT)).toEqual(["execute"]);
    expect(proposalVotes(legacy("approved", [VAULT]), multisig, VAULT)).toEqual([]);
  });

  it("offers nothing on an executed proposal", () => {
    expect(proposalVotes(proposal("executed", [VAULT, BOB]), multisig, VAULT)).toEqual([]);
  });

  it("offers only what the vault's permissions allow", () => {
    const watcher = { ...multisig, voters: [BOB], executors: [BOB] };
    expect(proposalVotes(proposal("active", []), watcher, VAULT)).toEqual([]);
    expect(proposalVotes(proposal("approved", [VAULT, BOB]), watcher, VAULT)).toEqual([]);
  });
});
