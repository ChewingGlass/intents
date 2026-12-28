import { BOB, VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { siblingsOf, walletLabel } from "./wallet-label";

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
