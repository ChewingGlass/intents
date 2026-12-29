// @vitest-environment jsdom

import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { BatchPage } from "@/Batch";
import type { BatchProposal } from "@/model/batch";
import { batchMultisig, batchProposal, MEMBER } from "@/test/batch";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

const calls = vi.hoisted(() => ({ transaction: vi.fn(), plan: vi.fn(), land: vi.fn() }));

vi.mock("@/Intent", () => ({ IntentPanel: () => null }));
vi.mock("@/devnet/chain-clock", () => ({
  chainNowMs: () => Date.now(),
  chainOrWallNowMs: () => Date.now(),
  refreshChainClock: async () => undefined,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({ owner: { address: "Owner" }, wallet: { vault: MEMBER } }),
}));
vi.mock("@/devnet/queries", async (original) => ({
  ...(await original<typeof import("@/devnet/queries")>()),
  useRentExemption: () => ({ data: undefined }),
}));
vi.mock("@/devnet/batch-transactions", () => ({
  readBatchTransaction: (_: unknown, number: number) => calls.transaction(number),
}));
vi.mock("@/devnet/batch-actions", () => ({
  planBatchAction: (...input: unknown[]) => calls.plan(...input),
  landBatchAction: (...input: unknown[]) => calls.land(...input),
}));

const described = (number: number) => ({
  description: `send ${number} SOL`,
  reading: { kind: "described", addresses: [] },
});

/// A planned text of one step, which stays valid for five minutes.
const step = (lead: string, landed: string, continuesAfter: number | null) => ({
  planned: {
    text: { text: lead, display: [lead], guarantees: [[]], keptOutputs: [] },
    preview: { alsoRuns: [], measuredMints: [], heldBack: [], implementations: [], builders: [] },
    serviceChosen: {
      issuedAt: Date.now() / 1000,
      expiresAt: Date.now() / 1000 + 300,
      relayLamports: null,
    },
  },
  lead,
  landed,
  continuesAfter,
});

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));
const button = (name: string) => screen.queryByRole("button", { name });

async function press(name: string) {
  fireEvent.click(screen.getByRole("button", { name }));
  await settle();
}

function page(proposals: BatchProposal[]) {
  const multisig = batchMultisig(proposals);
  const wallet = testWallet({ vault: MEMBER, offered: NOTHING_OFFERED, multisigs: [multisig] });

  return <BatchPage wallet={wallet} multisig={multisig} index="7" onLanded={() => undefined} />;
}

/// Opens the page, and answers the function that shows devnet's next state on it.
async function openPage(proposal: BatchProposal) {
  installDomStubs();
  const client = new QueryClient();
  const wrapped = (proposals: BatchProposal[]) => (
    <QueryClientProvider client={client}>{page(proposals)}</QueryClientProvider>
  );
  const { rerender } = render(wrapped([proposal]));
  await settle();

  return async (proposals: BatchProposal[]) => {
    rerender(wrapped(proposals));
    await settle();
  };
}

beforeEach(() => {
  for (const call of Object.values(calls)) call.mockReset();
  calls.transaction.mockImplementation(async (number: number) => described(number));
  calls.land.mockResolvedValue("5ignature111111111111");
});

afterEach(cleanup);

describe("the batch page", () => {
  it("keeps every transaction in view through each part of an approval", async () => {
    calls.plan
      .mockResolvedValueOnce(step("Part 4 to 6", "Reviewed transactions 4 to 6", 6))
      .mockResolvedValueOnce(step("Part 7 to 8", "Approved batch #7", null));
    const show = await openPage(batchProposal({}, { reviewed: 3 }));
    expect(screen.getAllByText("Recorded as reviewed")).toHaveLength(3);

    await press("Approve");
    await press("Sign");

    expect(screen.getByRole("status").textContent).toBe("Reviewed transactions 4 to 6.");
    expect((await screen.findAllByText("Part 7 to 8")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Send \d SOL/)).toHaveLength(8);

    await press("Sign");
    await show([]);

    expect(screen.getByRole("status").textContent).toBe("Approved batch #7.");
    expect(screen.getByText(/no open batch #7/)).toBeTruthy();
  });

  it("moves to the next part when a part lands elsewhere", async () => {
    calls.plan
      .mockResolvedValueOnce(step("Part 1 to 3", "Reviewed", 3))
      .mockResolvedValueOnce(step("Part 4 to 6", "Reviewed", 6));
    const show = await openPage(batchProposal());
    await press("Approve");
    await show([batchProposal({}, { reviewed: 3 })]);

    expect(screen.queryByText("Part 1 to 3")).toBeNull();
    expect(screen.getAllByText("Part 4 to 6").length).toBeGreaterThan(0);
  });

  it("closes the review when the member's vote lands elsewhere", async () => {
    calls.plan.mockResolvedValue(step("Part 1 to 8", "Approved", null));
    const show = await openPage(batchProposal());
    await press("Approve");
    await show([batchProposal({ approvals: [MEMBER] })]);

    expect(button("Sign")).toBeNull();
    expect(button("Approve")).toBeNull();
  });

  it("shows a transaction that does not decode and offers only the rejection", async () => {
    calls.transaction.mockImplementation(async (number: number) =>
      number === 5
        ? { description: "an unknown transaction", reading: { kind: "stale", reason: "no" } }
        : described(number)
    );
    await openPage(batchProposal());

    expect(screen.getByText(/An unknown transaction/)).toBeTruthy();
    expect(button("Approve")).toBeNull();
    expect(button("Reject")).toBeTruthy();
    expect(screen.getByText(/You cannot approve this batch/)).toBeTruthy();
  });

  it("continues an execution at the next transaction", async () => {
    calls.plan
      .mockResolvedValueOnce(step("Runs 4", "Executed transaction 4", 4))
      .mockResolvedValueOnce(step("Runs 5", "Executed transaction 5", 5));
    await openPage(batchProposal({ status: "approved" }, { nextExecution: 4 }));
    expect(screen.getAllByText("Executed")).toHaveLength(3);
    expect(screen.getByText("Runs next")).toBeTruthy();

    await press("Execute");
    await press("Sign");

    expect((await screen.findAllByText("Runs 5")).length).toBeGreaterThan(0);
  });

  it("offers a new preview after a failed signature", async () => {
    calls.plan.mockResolvedValue(step("Part 1 to 3", "Reviewed", 3));
    calls.land.mockRejectedValue(new Error("the part already landed"));
    await openPage(batchProposal());
    await press("Approve");
    await press("Sign");
    await press("Refresh preview");

    expect(calls.plan).toHaveBeenCalledTimes(2);
  });
});
