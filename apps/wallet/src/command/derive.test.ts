import { describe, expect, it } from "vitest";

import { grammarOf } from "@/command/derive";
import type { Phrase } from "@/command/grammar";
import { actionOf } from "@/data";
import { definition, GENERIC } from "@/test/definitions";

/// A grammar as one line: the verb, filler words, and each slot as `<label>`.
const line = (phrase: Phrase | null) =>
  phrase === null
    ? null
    : [
        phrase.verbs[0],
        ...phrase.steps.map((step) =>
          step.kind === "word" ? step.words[0] : `<${step.label.toLowerCase()}>`
        ),
      ].join(" ");

describe("grammarOf derives a command from the display", () => {
  it("reads token.transfer as a send", () => {
    const phrase = grammarOf(definition("chewing.glass/token.transfer"), actionOf("send"));
    expect(line(phrase)).toBe("send <amount> <token> to <recipient>");
    expect(phrase?.steps.filter((step) => step.kind === "slot").map((step) => step.target)).toEqual(
      [{ page: "amount" }, { page: "token" }, { page: "recipient" }]
    );
  });

  it("drops the inputs the page fills with the words that introduce them", () => {
    const phrase = grammarOf(definition("chewing.glass/token.create"), actionOf("createToken"));
    expect(line(phrase)).toBe("create token <name> <symbol> and mint <amount> via <token program>");
  });

  it("drops a computed bound with its filler in a swap", () => {
    const phrase = grammarOf(definition("chewing.glass/token.swap"), actionOf("swap"));
    expect(line(phrase)).toBe("swap <amount> <token> <token to receive> via <venue>");
  });

  it("keeps a display's own words, even where they read as a description", () => {
    const phrase = grammarOf(definition("chewing.glass/stake.delegate"), actionOf("stake"));
    expect(line(phrase)).toBe(
      "stake <amount> with validator whose vote account is <validator or pool>"
    );
  });

  it("reads a proposal's intent as the display of the interface it holds", () => {
    const phrase = grammarOf(
      definition("chewing.glass/multisig.propose"),
      actionOf("propose"),
      definition("chewing.glass/token.transfer")
    );
    expect(line(phrase)).toBe("propose transaction send <amount> <token> to <recipient>");
  });

  it("derives a registry action's command from its fields", () => {
    const forget = GENERIC.find((action) =>
      action.interface.startsWith("chewing.glass/labels.remove")
    );
    if (forget === undefined) throw new Error("no labels.remove");
    const phrase = grammarOf(definition("chewing.glass/labels.remove"), forget);
    expect(line(phrase)).toBe("forget labels of <addresses>");
    expect(phrase?.steps.at(-1)).toMatchObject({
      holds: "recipient",
      target: { input: "addresses" },
    });
  });

  it("offers no command for a display that starts with an input", () => {
    const described = {
      ...definition("chewing.glass/token.transfer"),
      display: "{inputs.amount} goes out",
    };
    expect(grammarOf(described, actionOf("send"))).toBeNull();
  });
});
