// @vitest-environment jsdom
import { base58 } from "@intents/client/encoding";
import { describe, expect, it } from "vitest";

import { REGISTRY } from "./registry-labels";
import { parseScope } from "./scope";

/// A frozen scope with no authority.
function frozenScopeAccount(rules: readonly string[]): Uint8Array {
  const bytes = new Uint8Array(536 + rules.length * 536);
  bytes.set([212, 27, 141, 63, 221, 164, 102, 214]);
  bytes[8] = 1;
  bytes[9] = 2;
  bytes[8 + 108] = 1;
  const view = new DataView(bytes.buffer);
  view.setUint16(8 + 2, 24, true);
  view.setUint32(8 + 70, 300, true);
  view.setBigUint64(8 + 508, 1800n, true);
  view.setBigUint64(8 + 516, 9000n, true);
  view.setUint32(532, rules.length, true);
  rules.forEach((rule, index) => {
    const start = 536 + index * 536;
    bytes.set(new TextEncoder().encode(rule), start + 32);
    bytes[start + 248] = rule.length;
  });

  return bytes;
}

const scopeAccount = (data: Uint8Array, owner = REGISTRY) => ({ owner, data });

describe("a frozen scope", () => {
  it("reads as frozen, without an authority, with its rules", () => {
    const rules = ["org:solana.org", "org:chewing.glass"];
    const scope = parseScope("frozen", scopeAccount(frozenScopeAccount(rules)));

    expect(scope.lock).toBe("frozen");
    expect(scope.authority).toBe(base58(new Uint8Array(32)));
    expect(scope.maximumAge).toBe(300);
    expect(scope.loosenDelayHours).toBe(24);
    expect(scope.minimumVersionAgeSeconds).toBe(1800n);
    expect(scope.minimumBuilderAgeSlots).toBe(9000n);
    expect(scope.guards).toEqual([]);
    expect(scope.follows).toBeNull();
    expect(scope.rules.map(({ rule }) => rule)).toEqual(rules);
    expect(scope.lock).toBe("frozen");
  });

  it("reads its kind and the wallet that created it", () => {
    const bytes = frozenScopeAccount([]);
    const indexed = parseScope("indexed", scopeAccount(bytes));
    bytes.set(new Uint8Array(32).fill(7), 8 + 4);
    bytes[8 + 75] = 1;
    const own = parseScope("own", scopeAccount(bytes));

    expect([indexed.kind, own.kind]).toEqual(["indexed", "own"]);
    expect(own.creator).toBe(base58(new Uint8Array(32).fill(7)));
  });

  it("reads every guard of its own scope and the scope that it follows", () => {
    const bytes = frozenScopeAccount([]);
    bytes[8 + 109] = 2;
    bytes.fill(3, 8 + 116, 8 + 148);
    bytes.fill(4, 8 + 148, 8 + 180);
    bytes.fill(5, 8 + 214, 8 + 246);
    bytes.fill(6, 8 + 246, 8 + 278);
    bytes.fill(7, 8 + 76, 8 + 108);
    const address = (byte: number) => base58(new Uint8Array(32).fill(byte));
    const scope = parseScope("guarded", scopeAccount(bytes));

    expect(scope.guards).toEqual([
      { program: address(3), config: address(4) },
      { program: address(5), config: address(6) },
    ]);
    expect(scope.follows).toBe(address(7));
  });

  it("refuses an account that another program owns", () => {
    const account = scopeAccount(frozenScopeAccount([]), base58(new Uint8Array(32).fill(9)));

    expect(() => parseScope("forged", account)).toThrow(/scope account is invalid/);
  });

  it("refuses a guard count above the registry's four", () => {
    const bytes = frozenScopeAccount([]);
    bytes[8 + 109] = 5;

    expect(() => parseScope("guarded", scopeAccount(bytes))).toThrow();
  });
});
