// A wallet state for tests: a vault with SOL and USDC, one contact, one coin and one validator.

import type { WalletState } from "@/data";
import { TOKENS } from "@/tokens";

// biome-ignore lint/security/noSecrets: a public devnet address.
export const VAULT = "6cuXPRvrzWe27jcc8UJs48oHmvBMjRDYY3AZhucYxSHy";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const BOB = "devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const COIN_MINT = "EgnW7FZoiiRcZDEkRweBf3NPz3HkVDQ7TBLu4eiJ6s8a";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const VOTE = "vgcDar2pryHvMgPkKaZfh8pQy4BJxv7SpwUG7zinWjG";

export function testWallet(overrides: Partial<WalletState> = {}): WalletState {
  return {
    vault: VAULT,
    owner: "FzXXuvKzowner1111111111111111111111111111111",
    ownerWallet: "Test key",
    // biome-ignore lint/security/noSecrets: a public devnet address.
    feePayer: "HoQr6SDri3Lp2d6PYhifSLtn7aUmF4ZXzUeZsYb9m1H3",
    holdings: [
      { ...TOKENS.SOL, amount: 1.5 },
      { ...TOKENS.USDC, amount: 20 },
      {
        mint: COIN_MINT,
        symbol: "GLAS",
        name: "Glass Coin",
        decimals: 6,
        color: "pink",
        amount: 1000,
      },
    ],
    stakes: [],
    earn: [],
    liquid: [],
    coins: [
      {
        symbol: "GLAS",
        name: "Glass Coin",
        mint: COIN_MINT,
        virtualSol: 0.35,
        virtualTokens: 900_000_000,
      },
    ],
    collectibles: [],
    mintable: [],
    multisigs: [],
    validators: [{ kind: "validator", name: "Validator vgcD…nWjG", vote: VOTE, commission: 0 }],
    book: [{ name: "bob", address: BOB, kind: "person" }],
    offered: null,
    ...overrides,
  };
}
