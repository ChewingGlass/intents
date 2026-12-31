import { BOB, VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { siblingsOf, unnamedScope, walletLabel } from "./wallet-label";

const WALLETS = [
  { vault: VAULT, index: 0 },
  { vault: BOB, index: 1 },
];

describe("walletLabel", () => {
  it("says whether the name is stored, the index name, or not yet read", () => {
    const book = [{ name: "savings", address: VAULT, kind: "wallet" }];

    const wallet = { vault: VAULT, index: 0 };

    expect(walletLabel(wallet, book)).toEqual({ kind: "stored", name: "savings" });
    expect(walletLabel(wallet, [])).toEqual({ kind: "fallback", name: "Bunker 0" });
    expect(walletLabel(wallet, undefined)).toEqual({ kind: "unread", name: "Bunker 0" });
  });
});

describe("siblingsOf", () => {
  it("names each other wallet by its own book, or by its index", () => {
    const book = [{ name: "savings", address: BOB, kind: "wallet" }];

    expect(siblingsOf(WALLETS, [undefined, book], VAULT)).toEqual([
      { name: "savings", address: BOB },
    ]);
    expect(siblingsOf(WALLETS, [undefined, undefined], VAULT)).toEqual([
      { name: "Bunker 1", address: BOB },
    ]);
  });
});

describe("unnamedScope", () => {
  const wallet = { vault: VAULT, index: 2, scope: { kind: "own" as const, address: BOB } };

  it("offers the label that the open text writes, after the bunker's name", () => {
    expect(unnamedScope(wallet, [])).toBe("Bunker 2 scope");
    expect(unnamedScope(wallet, [{ name: "savings", address: VAULT, kind: "wallet" }])).toBe(
      "savings scope"
    );
  });

  it("offers nothing for a labelled scope or a book that is not read", () => {
    expect(unnamedScope(wallet, [{ name: "mine", address: BOB, kind: "scope" }])).toBeNull();
    expect(unnamedScope(wallet, undefined)).toBeNull();
  });
});
