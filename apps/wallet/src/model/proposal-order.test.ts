import { describe, expect, it } from "vitest";

import type { Proposal } from "@/data";
import { newestFirst } from "@/model/proposal-order";

const proposal = (index: string): Proposal => ({
  index,
  transaction: `transaction-${index}`,
  status: "active",
  description: `proposal ${index}`,
  reading: { kind: "described", addresses: [] },
  approvals: [],
  voting: { kind: "unknown" },
  batch: null,
});

describe("the proposal order", () => {
  it("lists the highest transaction index first", () => {
    const read = ["1", "2", "10", "3"].map(proposal);

    expect(newestFirst(read).map((entry) => entry.index)).toEqual(["10", "3", "2", "1"]);
  });

  it("compares indexes past 2^53 exactly", () => {
    const read = ["9007199254740993", "9007199254740992"].map(proposal);

    expect(newestFirst([...read].reverse()).map((entry) => entry.index)).toEqual([
      "9007199254740993",
      "9007199254740992",
    ]);
  });
});
