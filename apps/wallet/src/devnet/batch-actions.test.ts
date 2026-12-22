import { beforeEach, describe, expect, it, vi } from "vitest";

import { landBatchAction, planBatchAction } from "@/devnet/batch-actions";
import { DevnetError } from "@/devnet/errors";
import type { Session } from "@/devnet/session";

const calls = vi.hoisted(() => ({ read: vi.fn(), plan: vi.fn(), run: vi.fn() }));

vi.mock("@/devnet/reads", () => ({
  serviceReads: { read: (request: unknown) => calls.read(request) },
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => calls.plan(...input),
  signPlanned: async () => "signature",
  run: (...input: unknown[]) => calls.run(...input),
}));

const SESSION = {
  owner: { address: "Owner" },
  wallet: { vault: "Member" },
} as unknown as Session;
const BATCH = { multisig: "Ops", index: "7" };

interface Intent {
  interface: string;
  inputs: Record<string, string>;
}

const plannedIntents = (): Intent[] => calls.plan.mock.calls.map(([[intent]]) => intent);

/// The batch read of a batch of `size` transactions.
const batchReads = (size: number, nextReview: number, nextExecution: number) =>
  calls.read.mockResolvedValue({
    outputs: {
      nextNumber: String(size + 1),
      nextReview: String(nextReview),
      nextExecution: String(nextExecution),
    },
  });

beforeEach(() => {
  calls.read.mockReset();
  calls.run.mockReset();
  calls.plan.mockReset();
  calls.plan.mockResolvedValue("planned");
});

describe("the approval of a batch", () => {
  it("resumes from the recorded progress and shortens a part that does not fit", async () => {
    batchReads(8, 4, 0);
    calls.plan.mockImplementation(async ([intent]: [Intent]) => {
      if (Number(intent.inputs.last) - Number(intent.inputs.first) > 1)
        throw new DevnetError({
          kind: "service",
          code: "doesNotFit",
          message: "too large",
          findings: [],
          logs: [],
          refusal: null,
        });

      return "planned";
    });

    const text = await planBatchAction("approve", BATCH, SESSION);

    expect(plannedIntents().at(-1)?.inputs).toMatchObject({
      member: "Member",
      multisig: "Ops",
      transactionIndex: "7",
      first: "4",
      last: "5",
    });
    expect(text).toMatchObject({
      landed: "Reviewed transactions 4 to 5 of batch #7",
      continuesAfter: 5,
    });
    expect(text.lead).toContain("transactions 4 to 5 of 8 and casts no vote. 3 more");
  });

  it("ends with the part that casts the vote", async () => {
    batchReads(8, 8, 0);
    const text = await planBatchAction("approve", BATCH, SESSION);

    expect(text).toMatchObject({ landed: "Approved batch #7", continuesAfter: null });
  });

  it("does not shorten a part for another refusal", async () => {
    batchReads(8, 1, 0);
    calls.plan.mockRejectedValue(new DevnetError({ kind: "wallet", reason: "refused" }));

    await expect(planBatchAction("approve", BATCH, SESSION)).rejects.toThrow();
    expect(calls.plan).toHaveBeenCalledTimes(1);
  });
});

describe("the execution of a batch", () => {
  it("continues at the transaction that devnet runs next", async () => {
    batchReads(8, 1, 4);
    const text = await planBatchAction("execute", BATCH, SESSION);

    expect(plannedIntents()[0]?.inputs).toMatchObject({ transactionNumber: "4" });
    expect(text).toMatchObject({
      landed: "Executed transaction 4 of batch #7",
      continuesAfter: 4,
    });
  });

  it("ends after the last transaction", async () => {
    batchReads(8, 1, 8);

    expect((await planBatchAction("execute", BATCH, SESSION)).continuesAfter).toBeNull();
  });

  it("plans nothing when none remains or the counts do not parse", async () => {
    batchReads(8, 1, 0);
    await expect(planBatchAction("execute", BATCH, SESSION)).rejects.toThrow();

    calls.read.mockResolvedValue({ outputs: { nextNumber: "9", nextExecution: "-1" } });
    await expect(planBatchAction("execute", BATCH, SESSION)).rejects.toThrow();

    expect(calls.plan).not.toHaveBeenCalled();
  });
});

describe("the single signatures of a batch", () => {
  it.each(["reject", "cancel", "closeReview"] as const)(
    "plans %s as one intent",
    async (action) => {
      const text = await planBatchAction(action, BATCH, SESSION);

      expect(calls.plan).toHaveBeenCalledTimes(1);
      expect(plannedIntents()[0]?.interface).toBe(`chewing.glass/multisig.${action}@^1`);
      expect(text.continuesAfter).toBeNull();
    }
  );

  it("refuses a relay answer without a landed transaction", async () => {
    calls.run.mockResolvedValue({ signatures: [] });

    await expect(landBatchAction(SESSION, "planned" as never)).rejects.toThrow();
  });
});
