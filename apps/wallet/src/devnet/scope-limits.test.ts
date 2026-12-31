// @vitest-environment jsdom
import { base58 } from "@intents/client/encoding";
import { describe, expect, it } from "vitest";
import { bookKindOfText, bookLimitText } from "@/model/book-limit";
import type { RawLimit } from "./scope";
import { describeLimits, inputsByHash, withDecimals } from "./scope-limits";

const TRANSFER = {
  id: "solana.org/token.transfer",
  version: "1.0.0",
  inputs: [
    { name: "to", type: "address" },
    { name: "mint", type: "mint" },
    { name: "amount", type: "u64", display: { amount: { mint: "mint" } } },
  ],
  outputs: [],
  display: "",
  postConditions: [],
};

async function hashOf(name: string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(name)));
}

function word(bytes: readonly number[]): Uint8Array {
  const value = new Uint8Array(32);
  value.set(bytes);

  return value;
}

describe("the limits of a scope entry", () => {
  it("reads each limit from the interface's input name and type", async () => {
    const sol = new Uint8Array(32);
    const limits: RawLimit[] = [
      { input: await hashOf("mint"), value: sol, op: 0, baseType: 13, array: false },
      {
        input: await hashOf("amount"),
        value: word([0x80, 0x96, 0x98]),
        op: 2,
        baseType: 4,
        array: false,
      },
    ];

    expect(describeLimits(limits, await inputsByHash(TRANSFER))).toEqual([
      `mint = ${base58(sol)}`,
      "amount <= 0.01",
    ]);
  });

  it("shows a limit on an input that the interface lacks by its hash", async () => {
    const limits: RawLimit[] = [
      { input: await hashOf("gone"), value: word([1]), op: 1, baseType: 1, array: false },
    ];

    expect(describeLimits(limits, await inputsByHash(TRANSFER))[0]).toMatch(
      /^input [0-9a-f]{8} < /
    );
  });

  it("reads a known recipients limit without a value", async () => {
    const limits: RawLimit[] = [
      { input: await hashOf("to"), value: new Uint8Array(32), op: 5, baseType: 12, array: false },
    ];

    expect(describeLimits(limits, await inputsByHash(TRANSFER))).toEqual(["to in label book"]);
  });

  it("reads the kind that a known recipients limit names", async () => {
    const kind = new Uint8Array(32);
    kind.set(new TextEncoder().encode("wallet"));
    kind[31] = 6;
    const limits: RawLimit[] = [
      { input: await hashOf("to"), value: kind, op: 5, baseType: 12, array: false },
    ];

    expect(describeLimits(limits, await inputsByHash(TRANSFER))).toEqual([
      "to in label book as wallet",
    ]);
  });

  it("parses the texts of a label book limit", () => {
    expect(bookKindOfText("in label book")).toBeNull();
    expect(bookKindOfText("in label book as wallet")).toBe("wallet");
    expect(bookKindOfText("in label book as Wallet")).toBeUndefined();
    expect(bookKindOfText("in label book as")).toBeUndefined();
    expect(bookLimitText("multisig")).toBe("in label book as multisig");
  });

  it("writes base units with the mint's decimals", () => {
    expect(withDecimals(1_500_000_000n, 9)).toBe("1.5");
    expect(withDecimals(7n, 0)).toBe("7");
    expect(withDecimals(2_000_000_000n, 9)).toBe("2");
  });
});
