import { BOB, VAULT } from "@intents/command/test/wallet";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { ProposalEffect } from "@/ProposalWords";
import { batchMultisig, batchProposal } from "@/test/batch";
import { testWallet } from "@/test/wallet";

const proposal = (over: Partial<Proposal>): Proposal => ({
  ...batchProposal({ status: "approved" }),
  batch: null,
  description: "send 1 SOL",
  ...over,
});

const multisig: MultisigAccount = { ...batchMultisig([]), threshold: 2 };
const wallet = testWallet({ vault: VAULT, book: [{ name: "bob", address: BOB, kind: "wallet" }] });

const effect = (shown: Proposal | null) =>
  renderToStaticMarkup(
    <ProposalEffect named={{ index: "7", proposal: shown }} multisig={multisig} wallet={wallet} />
  );

describe("what a vote's review says about the proposal", () => {
  it("shows what the proposal does and who voted on it", () => {
    const markup = effect(
      proposal({
        approvals: [VAULT, BOB],
        voting: { kind: "known", rejected: [], cancelled: [BOB], executable: true },
      })
    );

    expect(markup).toContain("Proposal #7");
    expect(markup).toContain("Send 1 SOL");
    expect(markup).toContain("Approved by you, bob. 1 of 2 votes to cancel, by bob.");
  });

  it("says that the wallet cannot show a transaction proposed outside the registry", () => {
    const markup = effect(proposal({ reading: { kind: "unchecked" } }));

    expect(markup).toContain("The wallet cannot show what it does");
  });

  it("says that the wallet does not list the proposal", () => {
    expect(effect(null)).toContain("The wallet does not list it as an open proposal");
  });
});
