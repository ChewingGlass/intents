import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";

import { applyText, editsBook, limitOfText, type ScopeState } from "./scope-state";

const OWN = { scope: "Own", vault: "Vault" };
const TRANSFER = "interface:solana.org/token.transfer@^1";

const state = (limits: ScopeState["restrictions"][number]["limits"]): ScopeState => ({
  lock: "editable",
  authority: OWN.vault,
  follows: null,
  loosenDelayHours: 0,
  allows: [],
  restrictions: [{ rule: TRANSFER, limits }],
  guards: [],
});

const labelsAdd = (kind: string): IntentRequest => ({
  interface: "solana.org/labels.add@^1",
  implementation: "solana.org/intents.labels.add@^1",
  inputs: { owner: OWN.vault, addresses: ["Bob"], labels: ["Bob"], kinds: [kind] },
});

describe("a label book limit in a text", () => {
  it("reads the kind that it names, and any kind without one", () => {
    expect(limitOfText("to in label book as wallet")).toEqual({
      name: "to",
      operator: 5,
      value: "wallet",
    });
    expect(limitOfText("to in label book")).toEqual({ name: "to", operator: 5, value: null });
    expect(limitOfText("to in label book as Wallet").operator).toBe(-1);
  });

  it("removes only the restriction of the same kind", () => {
    const narrow = (kind: string): IntentRequest => ({
      interface: "solana.org/scope.narrow@^1",
      implementation: "solana.org/intents.scope.narrow@^1",
      inputs: { scope: OWN.scope, remove: [`limit:${TRANSFER} where to in label book as ${kind}`] },
    });
    const held = state([{ name: "to", operator: 5, value: "wallet" }]);

    expect(applyText(held, [], [narrow("multisig")], OWN).state.restrictions).toHaveLength(1);
    expect(applyText(held, [], [narrow("wallet")], OWN).state.restrictions).toHaveLength(0);
  });
});

describe("the book after a text", () => {
  it("gives a held address the kind of an add, so the add counts as a change of the book", () => {
    const applied = applyText(
      state([]),
      [{ address: "Bob", kind: "wallet" }],
      [labelsAdd("mint")],
      OWN
    );

    expect(applied.book).toEqual([{ address: "Bob", kind: "mint" }]);
    expect(applied.changes).toBe(true);
    expect(editsBook(labelsAdd("mint"), OWN)).toBe(true);
    expect(editsBook({ ...labelsAdd("mint"), inputs: { owner: "Other" } }, OWN)).toBe(false);
  });
});
