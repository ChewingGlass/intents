import { short } from "@intents/command/model/addresses";
import { BOB, VAULT, VOTE } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { withOffers } from "@/model/proposal-offer";
import { testWallet } from "@/test/wallet";

const open: Proposal = {
  index: "3",
  transaction: VOTE,
  status: "active",
  description: `send 1 SOL to ${short(BOB)}`,
  reading: { kind: "described", addresses: [BOB] },
  approvals: [],
  voting: { kind: "known", rejected: [], cancelled: [], executable: false },
  batch: null,
};
const ops: MultisigAccount = {
  name: "ops",
  address: VOTE,
  vault: BOB,
  members: [VAULT],
  voters: [VAULT],
  executors: [VAULT],
  threshold: 1,
  timeLockSeconds: 0,
  holdings: [],
  proposals: [],
  firstListedIndex: "1",
};
const wallet = testWallet({ book: [{ name: "bob", address: BOB, kind: "wallet" }] });

const offer = (overrides: Partial<Proposal>) =>
  withOffers([{ ...ops, proposals: [{ ...open, ...overrides }] }], wallet)[0]?.proposals[0]?.offer;

describe("withOffers", () => {
  it("names the addresses of a description as the page does", () => {
    expect(offer({})).toEqual({
      form: "transaction",
      verbs: ["approve", "reject"],
      description: "send 1 SOL to bob",
    });
  });

  it("leaves out a vote that the vault already gave", () => {
    expect(offer({ approvals: [VAULT] })?.verbs).toEqual(["reject"]);
  });

  it("tells a change of the multisig and a batch from a transaction", () => {
    expect(offer({ configures: true })?.form).toBe("change");
    expect(
      offer({ batch: { size: 2, reviewed: 1, nextExecution: 1, creator: VAULT } })
    ).toMatchObject({
      form: "batch",
      verbs: ["approve", "reject", "close"],
    });
  });

  it("lets only the creator of a draft batch add to it, and open it once it holds a transaction", () => {
    const draft = (creator: string, size: number) =>
      offer({ status: "draft", batch: { size, reviewed: 0, nextExecution: null, creator } })?.verbs;

    expect(draft(VAULT, 0)).toEqual(["add"]);
    expect(draft(VAULT, 2)).toEqual(["add", "open"]);
    expect(draft(BOB, 2)).toEqual([]);
  });
});
