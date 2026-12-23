import { NO_LOOKUPS } from "@intents/command/lookups";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { OFFERED } from "@intents/command/test/definitions";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { voteButtons } from "@/model/votes";
import { proposalActions } from "@/ProposalActions";
import { testWallet } from "@/test/wallet";

const ops: MultisigAccount = {
  name: "Ops",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  members: [VAULT, BOB],
  voters: [VAULT, BOB],
  executors: [VAULT, BOB],
  threshold: 1,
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

function placed(shown: Proposal, threshold = 1) {
  const multisig = { ...ops, threshold, proposals: [shown] };
  const wallet = testWallet({ offered: OFFERED, multisigs: [multisig] });
  const context = {
    wallet,
    offered: OFFERED,
    scope: { kind: "multisig" as const, name: "Ops" },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };
  const { votes, candidates } = proposalActions(shown, multisig, context);
  return Object.fromEntries(
    voteButtons(candidates, votes).map((button) => [button.label, button.offered.placement])
  );
}

const end = (text: string) => ({ text, caret: text.length });

describe("proposalActions", () => {
  it("places the registry's votes of an active proposal in the multisig's bar", () => {
    expect(placed(proposal("active", []))).toEqual({
      "Approve transaction": end("approve transaction #3"),
      "Approve change": end("approve change #3"),
      Reject: end("reject transaction #3"),
    });
  });

  it("places the executions and the cancellation of an approved proposal", () => {
    expect(placed(proposal("approved", [VAULT]))).toEqual({
      "Execute transaction": end("execute transaction #3"),
      "Execute change": end("execute change #3"),
      Cancel: end("cancel transaction #3"),
    });
  });

  it("places only the rejection on a proposal that the vault approved and that waits for others", () => {
    expect(placed(proposal("active", [VAULT]), 2)).toEqual({
      Reject: end("reject transaction #3"),
    });
  });

  it("keeps a proposal index above the safe integer range exact", () => {
    const large = { ...proposal("active", []), index: "9007199254740993" };
    const text = "reject transaction #9007199254740993";

    expect(placed(large).Reject).toEqual({ text, caret: text.length });
  });
});
