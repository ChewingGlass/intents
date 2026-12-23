// How a command reads the words of its options and of the values that a program fixes.

import { describe, expect, it } from "vitest";

import { typedValue } from "#/fill/values";
import { slotsOf } from "#/model/actions";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const SCOPE = "Stake11111111111111111111111111111111111111";
const context = testContext({ ownScope: SCOPE });
const read = (text: string) => parse(wordsOf(text), context);
const problems = (text: string) => checked(read(text), context).problems;

describe("option words", () => {
  it("names the options that a command still takes when a word is no part of it", () => {
    expect(problems("send 1 sol to bob foo")["@extra"]).toMatch(
      /^"foo" is no part of this command\. Remove it, or add an option: memo, /
    );
  });

  it("takes an option's word with or without its last s", () => {
    for (const word of ["follow", "follows"])
      expect(read(`make scope ${word} ${VOTE}`).values.follows).toBe(VOTE);
  });
});

describe("scope lock", () => {
  const lockOf = (text: string) => {
    const parsed = read(text);
    const { action, values, acting } = parsed;
    const step = action === null ? undefined : slotsOf(action).find((one) => one.key === "lock");
    if (action === null || step === undefined) throw new Error("no lock slot");

    return typedValue(step, values.lock ?? "", { context, action, values, acting });
  };

  it("takes the name that the pages show and the program's own word", () => {
    for (const typed of ["narrow only", "Narrow only", "narrowOnly"]) {
      expect(problems(`set lock of scope ${SCOPE} to ${typed}`)).toEqual({});
      expect(lockOf(`set lock of scope ${SCOPE} to ${typed}`)).toBe("narrowOnly");
    }

    expect(lockOf("create scope 1 with rules a lock narrow only authority none")).toBe(
      "narrowOnly"
    );
  });

  it("lists the locks, and names them when the value is another word", () => {
    const text = `set lock of scope ${SCOPE} to `;
    expect(hintAt(text, text.length, context).items.map((item) => item.label)).toEqual([
      "editable",
      "narrow only",
      "frozen",
    ]);
    expect(problems(`${text}open`).lock).toBe("open is not one of editable, narrow only or frozen");
  });
});

describe("scope rules", () => {
  const RULES = ["org:chewing.glass", "org:ore.com"];
  const withRules = testContext({ ownScope: SCOPE, ownScopeRules: RULES });
  const labels = (text: string) =>
    hintAt(text, text.length, withRules).items.map((item) => item.label);

  it("lists the rules of the wallet's own scope that the command does not remove yet", () => {
    expect(labels(`narrow scope ${SCOPE} remove `)).toEqual(RULES);
    expect(labels(`narrow scope ${SCOPE} remove org:ore.com, `)).toEqual(["org:chewing.glass"]);
  });

  it("lists no rule for another scope", () => {
    expect(labels(`narrow scope ${VOTE} remove `)).toEqual([]);
  });
});
