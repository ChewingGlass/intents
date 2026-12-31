import { describe, expect, it } from "vitest";

import { CATALOG, TRANSFER, TRANSFER_ALL } from "@/test/catalog";
import {
  type HeldEntry,
  heldRestrictionText,
  labelsLimit,
  limitSends,
  payReach,
  sendLimits,
} from "./send-limits";

const IN_LABEL_BOOK = [{ name: "to", operator: 5, value: "wallet" }];

const reachOf = (allows: HeldEntry[], restrictions: HeldEntry[] = []) =>
  payReach({ allows, restrictions }, CATALOG).map(({ action, reach }) => [action.id, reach]);

describe("who a bunker can pay", () => {
  it("is anyone under a publisher's rule, because the wider allow entry wins", () => {
    expect(
      reachOf([
        { rule: "org:solana.org", limits: [] },
        { rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK },
      ])
    ).toEqual([
      [TRANSFER, "anyone"],
      [TRANSFER_ALL, "anyone"],
    ]);
  });

  it("is the labeled addresses when only a label book entry permits a send", () => {
    expect(reachOf([{ rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK }])).toEqual([
      [TRANSFER, "labeled"],
      [TRANSFER_ALL, "none"],
    ]);
  });

  it("is cut by a restriction, whichever allow entry permits the send", () => {
    const publisher = [{ rule: "org:solana.org", limits: [] }];

    expect(
      reachOf(publisher, [{ rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK }])
    ).toEqual([
      [TRANSFER, "labeled"],
      [TRANSFER_ALL, "anyone"],
    ]);
    expect(reachOf(publisher, [{ rule: `interface:${TRANSFER_ALL}@^1`, limits: [] }])).toEqual([
      [TRANSFER, "anyone"],
      [TRANSFER_ALL, "none"],
    ]);
  });

  it("is not cut by a restriction that bounds only the amount", () => {
    const amount = [{ name: "amount", operator: 2, value: "5" }];

    expect(
      reachOf(
        [{ rule: "org:solana.org", limits: [] }],
        [{ rule: "org:solana.org", limits: amount }]
      )
    ).toEqual([
      [TRANSFER, "anyone"],
      [TRANSFER_ALL, "anyone"],
    ]);
  });

  it("reads the amount limits of each send, from allow entries and restrictions", () => {
    const limits = [
      { name: "amount", operator: 2, value: "500" },
      { name: "mint", operator: 0, value: "USDC" },
    ];
    const held = (allows: HeldEntry[], restrictions: HeldEntry[]) => ({ allows, restrictions });

    expect(sendLimits(held([{ rule: `interface:${TRANSFER}@^1`, limits }], []), CATALOG)).toEqual([
      "Send … to …: Amount at most 500. Mint is USDC.",
    ]);
    expect(
      sendLimits(
        held(
          [{ rule: "org:solana.org", limits: [] }],
          [{ rule: `interface:${TRANSFER}@^1`, limits }]
        ),
        CATALOG
      )
    ).toEqual(["Send … to …: Amount at most 500. Mint is USDC."]);
    expect(sendLimits(held([{ rule: "org:solana.org", limits: [] }], []), CATALOG)).toEqual([]);
  });
});

describe("the change that limits each send", () => {
  it("adds a restriction of each send that the scope runs, and keeps every entry", () => {
    const held = { allows: [{ rule: `interface:${TRANSFER}@^1`, limits: [] }], restrictions: [] };

    expect(limitSends({ held, catalog: CATALOG, limitsFor: labelsLimit })).toEqual({
      add: [`limit:interface:${TRANSFER}@^1 where to in label book as wallet`],
      blocked: [],
      problem: null,
    });
  });

  it("leaves out a send that a deny blocks, and refuses when no send runs", () => {
    const held = {
      allows: [{ rule: `interface:${TRANSFER}@^1`, limits: [] }],
      restrictions: [{ rule: `interface:${TRANSFER}@^1`, limits: [] }],
    };

    expect(limitSends({ held, catalog: CATALOG, limitsFor: labelsLimit }).problem).toContain(
      "cannot send"
    );
  });

  it("refuses a labeled addresses limit that a limit to another kind contradicts", () => {
    const multisig = [{ name: "to", operator: 5, value: "multisig" }];
    const held = {
      allows: [{ rule: `interface:${TRANSFER}@^1`, limits: multisig }],
      restrictions: [],
    };

    expect(limitSends({ held, catalog: CATALOG, limitsFor: labelsLimit }).problem).toContain(
      "No send could pass both"
    );
    expect(payReach(held, CATALOG).find(({ action }) => action.id === TRANSFER)?.reach).toBe(
      "labeled"
    );
    const both = {
      ...held,
      restrictions: [{ rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK }],
    };
    expect(payReach(both, CATALOG).find(({ action }) => action.id === TRANSFER)?.reach).toBe(
      "none"
    );
  });

  it("writes a held restriction back as the text that adds it", () => {
    expect(heldRestrictionText({ rule: "org:ore.com", limits: [] })).toBe("deny:org:ore.com");
    expect(heldRestrictionText({ rule: `interface:${TRANSFER}@^1`, limits: IN_LABEL_BOOK })).toBe(
      `limit:interface:${TRANSFER}@^1 where to in label book as wallet`
    );
    expect(
      heldRestrictionText({
        rule: `interface:${TRANSFER}@^1`,
        limits: [{ name: "memo", operator: 0, value: null }],
      })
    ).toBeNull();
  });
});
