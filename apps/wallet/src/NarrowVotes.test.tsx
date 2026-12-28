// @vitest-environment jsdom

import { NO_LOOKUPS } from "@intents/command/lookups";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { OFFERED } from "@intents/command/test/definitions";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { MultisigAccount, Proposal } from "@/data";
import { voteButtons } from "@/model/votes";
import { NarrowVotes, proposalActions } from "@/ProposalActions";
import { testWallet } from "@/test/wallet";
import { TOUCH_BUTTON } from "@/touch";

afterEach(cleanup);

const ops: MultisigAccount = {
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

const active: Proposal = {
  index: "3",
  transaction: BOB,
  status: "active",
  description: "send 1 SOL",
  reading: { kind: "described", addresses: [] },
  approvals: [],
  voting: { kind: "known", rejected: [], cancelled: [], executable: false },
  batch: null,
};

function buttonsOf(shown: Proposal) {
  const multisig = { ...ops, proposals: [shown] };
  const context = {
    wallet: testWallet({ offered: OFFERED, multisigs: [multisig] }),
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
  return voteButtons(candidates, votes);
}

describe("the votes of a proposal row below md", () => {
  it("shows the approval as a button of touch size, and keeps the rejection in the menu", () => {
    const onStart = vi.fn();
    render(<NarrowVotes buttons={buttonsOf(active)} onStart={onStart} />);

    const approve = screen.getByRole("button", { name: "Approve transaction" });
    expect(approve.className).toContain(TOUCH_BUTTON);
    expect(screen.queryByRole("button", { name: "Reject" })).toBeNull();
    expect(screen.getByRole("button", { name: "More actions" })).toBeTruthy();

    fireEvent.click(approve);
    expect(onStart).toHaveBeenCalledTimes(1);
  });

  it("leads an approved proposal with its execution", () => {
    const approved = {
      ...active,
      status: "approved",
      approvals: [VAULT, BOB],
      voting: { ...active.voting, executable: true },
    };
    render(<NarrowVotes buttons={buttonsOf(approved)} onStart={vi.fn()} />);

    expect(screen.getByRole("button", { name: "Execute transaction" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  });

  it("shows nothing when no vote fits", () => {
    const { container } = render(<NarrowVotes buttons={[]} onStart={vi.fn()} />);
    expect(container.innerHTML).toBe("");
  });
});
