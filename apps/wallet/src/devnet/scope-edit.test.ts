// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import { actionIntents, rulesOf, rulesProblem } from "./scope-edit";
import type { Session } from "./session";

const VAULT = "Vau1t11111111111111111111111111111111111111";
const SCOPE = "5copeAddress11111111111111111111111111111111";
const FOLLOWED = "Fo11owed111111111111111111111111111111111111";

const session = {
  wallet: { vault: VAULT, scope: { kind: "own", address: SCOPE } },
} as unknown as Session;

describe("a scope change outside the command bar", () => {
  it("follows a scope as the wallet's vault, for the wallet's scope", () => {
    expect(actionIntents(session, { follows: FOLLOWED })).toEqual([
      {
        interface: "solana.org/scope.follow@^1",
        implementation: "solana.org/intents.scope.follow@^1",
        inputs: { scope: SCOPE, authority: VAULT, follows: FOLLOWED },
      },
    ]);
  });

  it("signs the recorded intents of a waiting change again as they are", () => {
    const intents = [
      { interface: "solana.org/scope.widen@1.1.0", implementation: "i", inputs: {} },
    ];

    expect(actionIntents(session, { intents })).toEqual(intents);
  });
});

describe("the rules of a new scope", () => {
  it("reads rules separated by spaces or commas, and refuses text that is not a rule", () => {
    expect(rulesOf("org:a, interface:b/c@^1  impl:d/e@1.0.0")).toEqual([
      "org:a",
      "interface:b/c@^1",
      "impl:d/e@1.0.0",
    ]);
    expect(rulesProblem(["org:a"])).toBeNull();
    expect(rulesProblem(["swap"])).toBe(
      "swap is not a rule. A rule starts with org:, interface: or impl:."
    );
  });
});
