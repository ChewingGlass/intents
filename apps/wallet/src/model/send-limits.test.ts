import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER, TRANSFER_ALL } from "@/test/catalog";
import { type HeldEntry, payReach, sendLimits } from "./send-limits";

const reachOf = (entries: HeldEntry[]) =>
  payReach(entries, CATALOG).map(({ action, reach }) => [action.id, reach]);

describe("who a bunker can pay", () => {
  it("is anyone under a publisher's rule, because the wider entry wins", () => {
    expect(
      reachOf([
        { rule: "org:chewing.glass", limits: [] },
        { rule: `interface:${TRANSFER}@^1`, limits: [{ name: "to", operator: 5, value: null }] },
      ])
    ).toEqual([
      [TRANSFER, "anyone"],
      [TRANSFER_ALL, "anyone"],
    ]);
  });

  it("is the contacts when only a contacts entry permits a send", () => {
    expect(
      reachOf([
        { rule: `interface:${TRANSFER}@^1`, limits: [{ name: "to", operator: 5, value: null }] },
      ])
    ).toEqual([
      [TRANSFER, "contacts"],
      [TRANSFER_ALL, "none"],
    ]);
  });

  it("reads the amount limits of each send", () => {
    const limits = [
      { name: "amount", operator: 2, value: "500" },
      { name: "mint", operator: 0, value: "USDC" },
    ];

    expect(sendLimits([{ rule: `interface:${TRANSFER}@^1`, limits }], CATALOG)).toEqual([
      "Send … to …: Amount at most 500. Mint is USDC.",
    ]);
    expect(sendLimits([{ rule: "org:chewing.glass", limits: [] }], CATALOG)).toEqual([]);
  });
});
