// @vitest-environment jsdom
import { base58 } from "@intents/client/encoding";
import { describe, expect, it } from "vitest";

import { parseScope } from "./scope";
import { lockPermits } from "./scope-edit";

/// A frozen scope with no authority.
function frozenScopeAccount(rules: readonly string[]): Uint8Array {
  const bytes = new Uint8Array(382 + rules.length * 400);
  bytes.set([212, 27, 141, 63, 221, 164, 102, 214]);
  bytes[8] = 2;
  bytes[9] = 2;
  bytes[8 + 110] = 2;
  const view = new DataView(bytes.buffer);
  view.setUint32(8 + 70, 300, true);
  view.setUint16(8 + 74, rules.length, true);
  rules.forEach((rule, index) => {
    const start = 382 + index * 400;
    bytes.set(new TextEncoder().encode(rule), start + 32);
    bytes[start + 126] = rule.length;
  });

  return bytes;
}

describe("a frozen scope", () => {
  it("reads as frozen, without an authority, with its rules", () => {
    const rules = ["org:solana.org", "org:chewing.glass"];
    const scope = parseScope("frozen", frozenScopeAccount(rules));

    expect(scope.lock).toBe("frozen");
    expect(scope.authority).toBe(base58(new Uint8Array(32)));
    expect(scope.maximumAge).toBe(300);
    expect(scope.guard).toBeNull();
    expect(scope.rules.map(({ rule }) => rule)).toEqual(rules);
    expect(lockPermits(scope.lock, { kind: "widen", add: ["org:ore.com"] })).toBe(false);
  });

  it("reads the first guard of the list", () => {
    const bytes = frozenScopeAccount([]);
    bytes[8 + 111] = 1;
    bytes.fill(3, 8 + 118, 8 + 150);
    bytes.fill(4, 8 + 150, 8 + 182);

    expect(parseScope("guarded", bytes).guard).toEqual({
      program: base58(new Uint8Array(32).fill(3)),
      config: base58(new Uint8Array(32).fill(4)),
    });
  });
});
