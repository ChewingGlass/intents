// Which open proposals a multisig's verb offers, and what the box says about any other index.

import { describe, expect, it } from "vitest";

import { typedValue } from "#/fill/values";
import type { Proposal, ProposalOffer } from "#/model/wallet";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const proposal = (
  index: string,
  form: ProposalOffer["form"],
  ...verbs: ProposalOffer["verbs"]
): Proposal => ({
  index,
  description: `to ${BOB}`,
  approvals: [],
  offer: { form, verbs, description: `${form} for bob` },
});

const context = testContext(
  {
    multisigs: [
      {
        name: "ops",
        address: VOTE,
        vault: BOB,
        threshold: 2,
        holdings: [],
        firstListedIndex: "3",
        proposals: [
          proposal("3", "transaction", "approve", "reject"),
          proposal("4", "transaction", "reject"),
          proposal("5", "change", "approve", "reject"),
          proposal("6", "transaction", "execute", "cancel"),
          proposal("7", "batch", "approve", "reject", "close"),
        ],
      },
    ],
  },
  { kind: "multisig", name: "ops" }
);

const offered = (text: string) =>
  hintAt(text, text.length, context).items.map((item) => item.insert.trim());
const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;

describe("proposal slots", () => {
  it.each([
    ["approve transaction ", ["#3"]],
    ["approve change ", ["#5"]],
    ["reject transaction ", ["#3", "#4", "#5", "#7"]],
    ["execute transaction ", ["#6"]],
    ["execute change ", []],
    ["cancel transaction ", ["#6"]],
    ["close review of batch ", ["#7"]],
  ])("offers after %s only what the verb can act on", (text, indexes) => {
    expect(offered(text)).toEqual(indexes);
  });

  it("names the addresses of a proposal", () => {
    const text = "approve transaction ";
    expect(hintAt(text, text.length, context).items[0]?.label).toBe("#3 transaction for bob");
  });

  it("reads #8 as 8 and says that no open proposal has that number", () => {
    const problem = { transactionIndex: "no open proposal has the number 8" };
    expect(problems("approve transaction #8")).toEqual(problem);
    expect(problems("approve transaction 8")).toEqual(problem);
    expect(problems("approve transaction #3")).toEqual({});
    expect(problems("approve transaction 3")).toEqual({});
  });

  it("says that the verb cannot act on an open proposal", () => {
    expect(problems("approve transaction 4")).toEqual({
      transactionIndex: "you cannot approve transaction #4 now",
    });
  });

  it("takes an index before the list, and a batch whose votes are not open", () => {
    expect(problems("approve transaction #2")).toEqual({});
    expect(problems("open batch 9")).toEqual({});
  });

  it("sends #2 as the number 2", () => {
    const { action, values, acting } = parse(wordsOf("approve transaction #2"), context);
    const step = action?.phrase.steps.find((one) => one.kind === "slot");
    if (action === null || step?.kind !== "slot") throw new Error("no slot");

    const slot = { context, action, values, acting };
    expect(typedValue(step, values.transactionIndex ?? "", slot)).toBe("2");
  });
});
