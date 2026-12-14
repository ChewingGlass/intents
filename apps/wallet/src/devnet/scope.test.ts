// @vitest-environment jsdom
import { base58 } from "@sdp/intents-client/encoding";
import { describe, expect, it } from "vitest";

import { lockPermits, ownScopeRules, parseScope } from "./scope";

/// A frozen scope with no authority, as the registry stores the default scope.
function defaultScopeAccount(rules: readonly string[]): Uint8Array {
  const bytes = new Uint8Array(148 + rules.length * 400);
  bytes.set([212, 27, 141, 63, 221, 164, 102, 214]);
  bytes[8] = 1;
  bytes[9] = 2;
  const view = new DataView(bytes.buffer);
  view.setUint32(8 + 70, 300, true);
  view.setUint16(8 + 138, rules.length, true);
  rules.forEach((rule, index) => {
    const start = 148 + index * 400;
    bytes.set(new TextEncoder().encode(rule), start + 32);
    bytes[start + 126] = rule.length;
  });

  return bytes;
}

describe("the default scope", () => {
  it("reads as frozen, without an authority, with the default rules", () => {
    const rules = ["org:solana.org", "org:chewing.glass"];
    const scope = parseScope("default", defaultScopeAccount(rules));

    expect(scope.lock).toBe("frozen");
    expect(scope.authority).toBe(base58(new Uint8Array(32)));
    expect(scope.maximumAge).toBe(300);
    expect(scope.guard).toBeNull();
    expect(scope.rules.map(({ rule }) => rule)).toEqual(rules);
    expect(lockPermits(scope.lock, { kind: "widen", add: ["org:ore.com"] })).toBe(false);
  });

  it("keeps the default rules first in the rules of the wallet's own scope", () => {
    expect(ownScopeRules(["org:a", "org:b"], ["org:c", "org:a"])).toEqual([
      "org:a",
      "org:b",
      "org:c",
    ]);
  });
});
