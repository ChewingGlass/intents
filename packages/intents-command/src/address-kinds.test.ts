// What an address slot offers, by the kind of account that it takes.

import { describe, expect, it } from "vitest";

import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const SCOPE = "Stake11111111111111111111111111111111111111";
const context = testContext({ ownScope: SCOPE, siblings: [{ name: "Bunker 2", address: VOTE }] });

const hint = (text: string) => hintAt(text, text.length, context);
const labels = (text: string) => hint(text).items.map((item) => item.label);
const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;

describe("address slots by kind", () => {
  it("fills the current wallet's scope, and offers it and no contact when a command names one", () => {
    expect(labels("cancel pending loosening scope ")).toEqual(["This bunker's scope"]);
    expect(problems("cancel pending loosening")).toEqual({});
    expect(
      hint("cancel pending loosening ").items.find((item) => item.label === "scope")?.detail
    ).toBe("this bunker's scope");
  });

  it("offers no contact and no vault as a program, a buffer or a verifier", () => {
    for (const text of ["release ", "upgrade ", "migrate vector account to verifier "]) {
      expect(labels(text)).toEqual([]);
      expect(hint(text).header?.hint).toContain("is known here");
    }
  });

  it("says that a contact's name is no program", () => {
    expect(problems("upgrade carol").program).toBe("carol is not an address or a known program");
  });

  it("offers the owner's other wallets as recipients of a send, by name", () => {
    expect(hint("send 1 sol to ").items.find((item) => item.label === "Bunker 2")?.detail).toMatch(
      /^your bunker/
    );
    expect(problems("send 1 sol to bunker 2")).toEqual({});
    expect(labels("forget ")).not.toContain("Bunker 2");
  });
});
