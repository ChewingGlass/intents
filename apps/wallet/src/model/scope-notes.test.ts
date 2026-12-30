import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";

import { CATALOG, SWAP, TRANSFER } from "@/test/catalog";
import { guardOnLine, scopeNotes } from "./scope-notes";
import type { ScopeBefore } from "./scope-outcome";
import type { ScopeState } from "./scope-state";

const OWN = { scope: "Own", vault: "Vault" };
const PUBLISHER = { rule: "org:solana.org", limits: [] };

const stateOf = (overrides: Partial<ScopeState> = {}): ScopeState => ({
  lock: "editable",
  authority: OWN.vault,
  follows: null,
  loosenDelayHours: 0,
  allows: [PUBLISHER],
  restrictions: [],
  guards: [],
  ...overrides,
});

const bunker = (state = stateOf()): ScopeBefore => ({
  own: OWN,
  state,
  labeled: [],
  followed: new Map(),
});

const intent = (name: string, inputs: Record<string, unknown> = {}): IntentRequest => ({
  interface: `solana.org/${name}@1.0.0`,
  implementation: `solana.org/intents.${name}@1.0.0`,
  inputs: { scope: OWN.scope, authority: OWN.vault, ...inputs },
});

const notes = (state: ScopeState, ...intents: IntentRequest[]) =>
  scopeNotes(bunker(state), intents, CATALOG, 3_000_000n);

describe("the notes of a scope change", () => {
  it("say what the bunker can still do, that it applies now, and the rent", () => {
    expect(
      notes(stateOf(), intent("scope.story.allowPublisher", { organization: "ore.com" }))
    ).toEqual({
      lines: [
        "Can still send: yes, to anyone.",
        "Can still change its scope: yes.",
        "It applies as soon as you sign.",
        "It holds 0.003 SOL of rent, which you get back when you remove the rules.",
      ],
      waiting: null,
      turnsGuardOn: false,
    });
  });

  it("say that a loosening waits for the delay, and keep the rules that it adds", () => {
    const delayed = stateOf({ loosenDelayHours: 24 });
    const allow = intent("scope.story.allowPublisher", { organization: "ore.com" });

    expect(notes(delayed, allow)).toMatchObject({
      lines: expect.arrayContaining([
        "This change waits 24 hours. Then sign it again to finish it. You can cancel it until then.",
      ]),
      waiting: { added: ["org:ore.com"] },
    });
  });

  it("say the rent that a story returns when it keeps fewer rules", () => {
    const rules = stateOf({
      allows: [PUBLISHER, { rule: `interface:${SWAP}@^1`, limits: [] }],
    });
    const only = intent("scope.story.onlyActions", { actions: [`${TRANSFER}@^1`] });

    expect(notes(rules, only)?.lines).toContain("You get back 0.003 SOL of rent.");
  });

  it("leave to the one-way confirmation what the bunker can still do", () => {
    expect(notes(stateOf(), intent("scope.story.freeze"))?.lines).toEqual([
      "It applies as soon as you sign.",
    ]);
  });

  it("say that a first cap turns the guard on, and only the first one", () => {
    const cap = intent("guard.limitOutflow", { mint: "SOL", amount: "1" });

    expect(notes(stateOf(), cap)?.turnsGuardOn).toBe(true);
    expect(notes(stateOf({ guards: [SCOPE_GUARD_PROGRAM] }), cap)?.turnsGuardOn).toBe(false);
    expect(guardOnLine("0.0534 SOL")).toBe(
      "It turns on the spending guard of this bunker, so each later text runs through it. Its config and counter hold up to 0.0534 SOL of rent."
    );
  });

  it("say nothing of a text that leaves the scope alone", () => {
    expect(notes(stateOf(), { ...intent("token.transfer"), inputs: { to: "Bob" } })).toBeNull();
  });
});
