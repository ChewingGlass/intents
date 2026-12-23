import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { readBatchTransaction } from "@/devnet/batch-transactions";

const calls = vi.hoisted(() => ({ read: vi.fn(), naming: vi.fn() }));

vi.mock("@/devnet/reads", () => ({
  offeredRead: () => ({
    definition: { id: "chewing.glass/multisig.batch.part", version: "1.2.0" },
    implementations: [],
  }),
  batchedRead: (...input: unknown[]) => calls.read(...input),
}));
vi.mock("@/devnet/proposal-names", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/proposal-names")>()),
  intentNaming: (intent: unknown) => calls.naming(intent),
}));

const BATCH = { multisig: "Ops", index: "7" };
const read = () => readBatchTransaction(BATCH, 3, NOTHING_OFFERED);

beforeEach(() => {
  calls.read.mockReset();
  calls.naming.mockReset();
});

describe("a stored transaction of a batch", () => {
  it("names the intent of the one transaction that it asks for", async () => {
    const naming = { description: "send 1 SOL", reading: { kind: "described", addresses: [] } };
    calls.read.mockResolvedValue({ storedIntents: { executes: [{ interface: "x" }] } });
    calls.naming.mockReturnValue(naming);

    expect(await read()).toEqual(naming);
    expect(calls.naming).toHaveBeenCalledWith({ interface: "x" });
    expect(calls.read).toHaveBeenCalledWith(
      expect.objectContaining({
        inputs: { multisig: "Ops", transactionIndex: "7", first: "3", last: "3" },
      })
    );
  });

  it("says that a transaction is not one registry execute", async () => {
    calls.read.mockResolvedValue({ storedIntents: { executes: [null] } });

    expect((await read()).reading.kind).toBe("unchecked");
  });

  it.each([
    { name: "no stored intents", answer: {} },
    { name: "no value", answer: { storedIntents: { executes: [] } } },
    { name: "too many values", answer: { storedIntents: { executes: [{}, {}] } } },
  ])("does not name a transaction from an answer with $name", async ({ answer }) => {
    calls.read.mockResolvedValue(answer);

    expect((await read()).reading.kind).toBe("unread");
  });

  it("reports a failed read", async () => {
    calls.read.mockRejectedValue(new Error("offline"));

    expect((await read()).reading.kind).toBe("unread");
  });
});
