import { describe, expect, it } from "vitest";
import {
  type ComparedVersion,
  definitionDiff,
  diffSummary,
  jsonChanges,
  previousVersion,
  wordDiff,
} from "@/definition-diff";

// biome-ignore lint/security/noSecrets: a public program address.
const REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
const RECIPE = {
  kind: "program",
  program: REGISTRY,
  accounts: [{ name: "authority", address: "{inputs.authority}" }],
};

/// `solana.org/intents.scope.widen` 1.3.0 and 1.4.0 as devnet published them, in short.
const WIDEN_1_3 = {
  tier: 1,
  document: {
    id: "solana.org/intents.scope.widen",
    version: "1.3.0",
    implements: "solana.org/scope.widen@^1",
    message:
      "add entries to scope {inputs.scope}: {inputs.entries}; a limit: entry restricts all steps; pay at most {inputs.maxRent} SOL of rent",
    recipe: RECIPE,
    postConditions: [{ invokesOnly: [REGISTRY] }],
  },
};
const WIDEN_1_4 = {
  ...WIDEN_1_3,
  document: {
    ...WIDEN_1_3.document,
    version: "1.4.0",
    message:
      "add entries to scope {inputs.scope}: {inputs.entries}; pay at most {inputs.maxRent} SOL of rent",
  },
};

const changed = (from: ComparedVersion, to: ComparedVersion) =>
  definitionDiff(from, to)
    .filter((section) => section.changes.length > 0)
    .map((section) => section.key);

describe("a definition diff", () => {
  it("orders its sections by what matters to a signer", () => {
    expect(definitionDiff(WIDEN_1_3, WIDEN_1_3).map((section) => section.key)).toEqual([
      "message",
      "guarantees",
      "inputs",
      "recipe",
      "builder",
      "other",
    ]);
  });

  it("puts a changed message in its own section, and leaves out the version", () => {
    const sections = definitionDiff(WIDEN_1_3, WIDEN_1_4);

    expect(changed(WIDEN_1_3, WIDEN_1_4)).toEqual(["message"]);
    expect(sections[0]?.changes).toEqual([
      {
        kind: "changed",
        path: "message",
        before: WIDEN_1_3.document.message,
        after: WIDEN_1_4.document.message,
      },
    ]);
    expect(diffSummary(sections)).toBe(
      "Changed: Signed message. Every other section has no change."
    );
    expect(diffSummary(definitionDiff(WIDEN_1_3, WIDEN_1_3))).toBe(
      "The two versions hold the same definition."
    );
  });

  it("puts the builder program and its pin apart from the rest of the recipe", () => {
    const moved = {
      ...WIDEN_1_3,
      builderPin: { program: "B", deploymentSlot: 7 },
      document: { ...WIDEN_1_3.document, recipe: { ...RECIPE, program: "B" } },
    };

    expect(changed(WIDEN_1_3, moved)).toEqual(["builder"]);
    expect(changed(WIDEN_1_3, { ...WIDEN_1_3, tier: 3 })).toEqual(["other"]);
  });

  it("states a list of guarantees by what it added", () => {
    const added = { outflow: { from: "{inputs.authority}", max: "{inputs.maxRent}" } };
    const guarded = {
      ...WIDEN_1_3,
      document: {
        ...WIDEN_1_3.document,
        postConditions: [added, ...WIDEN_1_3.document.postConditions],
      },
    };

    expect(definitionDiff(WIDEN_1_3, guarded)[1]?.changes).toEqual([
      { kind: "added", path: "postConditions[0]", after: added },
    ]);
  });
});

describe("a structural diff", () => {
  it("names an input by its name, and one changed field by its path", () => {
    const before = {
      inputs: [
        { name: "amount", type: "u64" },
        { name: "owner", type: "address" },
      ],
    };
    const after = {
      inputs: [
        { name: "amount", type: "u64", default: "5" },
        { name: "owner", type: "address" },
        { name: "memo", type: "string" },
      ],
    };

    expect(jsonChanges(before, after, "")).toEqual([
      { kind: "added", path: "inputs[amount].default", after: "5" },
      { kind: "added", path: "inputs[memo]", after: { name: "memo", type: "string" } },
    ]);
  });

  it("pairs a changed element in place, and states a removed field", () => {
    expect(jsonChanges({ data: ["a", "b", "c"], gone: 1 }, { data: ["a", "x", "c"] }, "")).toEqual([
      { kind: "changed", path: "data[1]", before: "b", after: "x" },
      { kind: "removed", path: "gone", before: 1 },
    ]);
  });

  it("states a change of type as one change", () => {
    expect(
      jsonChanges({ restrictions: "notStated" }, { restrictions: { prohibited: [] } }, "")
    ).toEqual([
      { kind: "changed", path: "restrictions", before: "notStated", after: { prohibited: [] } },
    ]);
  });
});

describe("a word diff", () => {
  it("keeps the words that both texts hold", () => {
    expect(wordDiff("pay at most 5 SOL", "pay at most 7 SOL")).toEqual([
      { kind: "same", text: "pay at most " },
      { kind: "removed", text: "5" },
      { kind: "added", text: "7" },
      { kind: "same", text: " SOL" },
    ]);
  });

  it("gives the new text from the kept and added words", () => {
    const after = wordDiff(WIDEN_1_3.document.message, WIDEN_1_4.document.message)
      .filter((segment) => segment.kind !== "removed")
      .map((segment) => segment.text)
      .join("");

    expect(after).toBe(WIDEN_1_4.document.message);
  });
});

describe("the previous version", () => {
  it("skips a removed version, and the first has none", () => {
    const entries = [
      { version: "1.0.0", removed: false },
      { version: "1.1.0", removed: true },
      { version: "1.2.0", removed: false },
    ];

    expect(previousVersion(entries, "1.2.0")).toBe("1.0.0");
    expect(previousVersion(entries, "1.0.0")).toBeNull();
    expect(previousVersion(entries, "9.9.9")).toBeNull();
  });
});
