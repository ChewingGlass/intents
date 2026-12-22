import { describe, expect, it } from "vitest";

import { type BatchPart, type BatchService, nextParts, prepareNextPart } from "./batch-review";
import { type BatchedRead, ServiceError } from "./service";

const VOTE = { member: "Member1", multisig: "Multisig1", transactionIndex: "7", payer: "Payer1" };

const outputs = (nextReview: number, size: number) => ({
  nextNumber: String(size + 1),
  nextExecution: "1",
  nextReview: String(nextReview),
});

/// A batch of `size` whose parts fit when `fits` holds. `prepare` returns the stated range.
class Batch implements BatchService<string> {
  readonly reads: BatchedRead[] = [];
  readonly tried: string[] = [];
  reviewed = 0;

  constructor(
    private readonly size: number,
    private readonly fits: (first: number, last: number) => boolean
  ) {}

  async read(read: BatchedRead) {
    this.reads.push(read);
    return { outputs: outputs(this.reviewed + 1, this.size) };
  }

  async prepare(plan: Parameters<BatchService<string>["prepare"]>[0]) {
    const { first, last } = plan.intents[0]?.inputs ?? {};
    this.tried.push(`${first}-${last}`);
    if (!this.fits(Number(first), Number(last)))
      throw new ServiceError(422, "doesNotFit", "the text has 1300 bytes", null);

    return `${first}-${last}`;
  }

  async approveAll(): Promise<BatchPart[]> {
    const { part } = await prepareNextPart(this, VOTE);
    this.reviewed = part.last;

    return part.castsVote ? [part] : [part, ...(await this.approveAll())];
  }
}

describe("nextParts", () => {
  it("offers the longest part first and marks the part that casts the vote", () => {
    expect(nextParts(outputs(4, 6))).toEqual([
      { first: 4, last: 6, size: 6, castsVote: true },
      { first: 4, last: 5, size: 6, castsVote: false },
      { first: 4, last: 4, size: 6, castsVote: false },
    ]);
  });

  it("refuses a batch whose review is complete, and outputs that are not counts", () => {
    expect(() => nextParts(outputs(7, 6))).toThrow(/Close the review/);
    expect(() => nextParts({ nextNumber: "4" })).toThrow(/nextReview/);
    expect(() => nextParts({ nextNumber: 4, nextReview: "1" })).toThrow(/nextNumber/);
    expect(() => nextParts({ nextNumber: "4", nextReview: "-1" })).toThrow(/nextReview/);
  });
});

describe("prepareNextPart", () => {
  it("approves a small batch in one part", async () => {
    const batch = new Batch(3, () => true);
    await batch.approveAll();

    expect(batch.tried).toEqual(["1-3"]);
    expect(batch.reads[0]?.inputs).toEqual({
      member: "Member1",
      multisig: "Multisig1",
      transactionIndex: "7",
    });
  });

  it("shortens a part that does not fit, and covers the batch without a gap", async () => {
    const batch = new Batch(8, (first, last) => last - first < (first === 1 ? 2 : 3));
    const parts = await batch.approveAll();

    expect(batch.tried).toEqual(["1-3", "1-2", "3-5", "6-8"]);
    expect(parts.map((part) => part.castsVote)).toEqual([false, false, true]);
  });

  it("reports one transaction that does not fit, and any other refusal at once", async () => {
    const tooLarge = new Batch(2, () => false);
    await expect(tooLarge.approveAll()).rejects.toThrow("the text has 1300 bytes");
    expect(tooLarge.tried).toEqual(["1-2", "1-1"]);

    const refused = new ServiceError(422, "simulation", "the proposal does not take votes", null);
    const inactive: BatchService<string> = {
      read: async () => ({ outputs: outputs(1, 3) }),
      prepare: () => Promise.reject(refused),
    };
    await expect(prepareNextPart(inactive, VOTE)).rejects.toBe(refused);
  });
});
