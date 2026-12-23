// Which addresses the slots of a multisig's member changes offer and refuse.

import { describe, expect, it } from "vitest";

import { short } from "#/model/addresses";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, COIN_MINT, USDC_MINT, VAULT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const [CAROL, UNNAMED, OPS_VAULT] = [COIN_MINT, USDC_MINT, "11111111111111111111111111111112"];

const context = testContext(
  {
    book: [
      { name: "bob", address: BOB, kind: "person" },
      { name: "carol", address: CAROL, kind: "person" },
      { name: "me", address: VAULT, kind: "person" },
    ],
    multisigs: [
      {
        name: "ops",
        address: VOTE,
        vault: OPS_VAULT,
        threshold: 2,
        members: [VAULT, BOB, UNNAMED],
        holdings: [],
        proposals: [],
      },
    ],
  },
  { kind: "multisig", name: "ops" }
);

const offered = (text: string) =>
  hintAt(text, text.length, context).items.map(({ label }) => label);
const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;

describe("the member slots of a multisig's change", () => {
  it("offers each member to remove, and no other address", () => {
    expect(offered("propose removing ")).toEqual(["bob", "me", short(UNNAMED)]);
  });

  it("offers to add neither a member nor the multisig's own vault", () => {
    expect(offered("propose adding ")).toEqual(["carol"]);
  });

  it("says why a named address does not fit", () => {
    expect(problems("propose removing carol")).toEqual({
      oldMember: "carol is not a member of ops",
    });
    expect(problems("propose adding bob")).toEqual({ newMember: "bob is already a member of ops" });
    expect(problems("propose adding ops")).toEqual({ newMember: "ops is the vault of ops" });
    expect(problems("propose removing bob")).toEqual({});
    expect(problems("propose adding carol")).toEqual({});
  });
});
