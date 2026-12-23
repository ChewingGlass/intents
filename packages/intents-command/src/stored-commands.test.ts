// The commands that a proposal stores, and the way to them from a multisig's page.

import { describe, expect, it } from "vitest";

import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { wordsOf } from "#/words";

const context = testContext({}, { kind: "multisig", name: "treasury" });
const hint = (text: string) => hintAt(text, text.length, context);
const labels = (text: string) => hint(text).items.map((item) => item.label);
const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;

describe("a command that a proposal stores", () => {
  it("leaves out an action that needs a new signer", () => {
    expect(labels("propose transaction create ")).toEqual(
      expect.arrayContaining(["create organization"])
    );
    expect(labels("propose transaction create ")).not.toContain("create token");
    expect(labels("propose transaction launch")).toEqual([]);

    const wallet = testContext();
    expect(hintAt("create ", 7, wallet).items.map((item) => item.label)).toContain("create token");
  });

  it("says why it cannot hold such an action", () => {
    const reason = "create token makes a new account that must sign, so a proposal cannot hold it";
    expect(problems("propose transaction create token A B").transaction).toBe(reason);
    expect(hint("propose transaction create token").header?.hint).toBe(reason);
  });

  it("names the options of the stored command when a word is no part of it", () => {
    expect(problems("propose transaction send 1 sol to bob foo")["@extra"]).toContain("memo");
  });
});

describe("a wallet's command on a multisig's page", () => {
  it("points to the proposal that runs it, and Tab writes that", () => {
    const text = "send 1 sol to bob";
    expect(hint(text).header?.hint).toBe("a multisig runs this through a proposal");
    expect(labels(text)).toEqual([`propose transaction ${text}`]);
    expect(hint(text).tab).toBe(`propose transaction ${text} `);
    expect(hint(text).start).toBe(0);
  });

  it("finds the command by the start of its verb", () => {
    expect(labels("sen")).toEqual(["propose transaction send", "propose transaction send all"]);
  });

  it("keeps the multisig's own verbs alone when the text starts one", () => {
    expect(labels("approve t").every((label) => label.startsWith("approve"))).toBe(true);
  });
});
