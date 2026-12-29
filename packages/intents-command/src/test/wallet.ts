// A wallet for tests: a vault with SOL, USDC and a coin, one contact and one validator.

import type { TokenInfo } from "#/model/holdings";
import type { CommandWallet } from "#/model/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
export const VAULT = "6cuXPRvrzWe27jcc8UJs48oHmvBMjRDYY3AZhucYxSHy";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const VECTOR_ACCOUNT = "GmnjKgLVDNbwmKscwcpmVqiz4otgz9LQxwRhvyvsZdPE";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const BOB = "devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const COIN_MINT = "EgnW7FZoiiRcZDEkRweBf3NPz3HkVDQ7TBLu4eiJ6s8a";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const USDC_MINT = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const VOTE = "vgcDar2pryHvMgPkKaZfh8pQy4BJxv7SpwUG7zinWjG";

/// Native SOL. The spec takes the System program as its mint.
export const SOL: TokenInfo = {
  mint: "11111111111111111111111111111111",
  symbol: "SOL",
  name: "Solana",
  decimals: 9,
};

export function testWallet(overrides: Partial<CommandWallet> = {}): CommandWallet {
  return {
    vault: VAULT,
    secondsPerSlot: 0.4,
    vectorAccount: VECTOR_ACCOUNT,
    holdings: [
      { ...SOL, amount: 1.5, units: "1500000000" },
      {
        mint: USDC_MINT,
        symbol: "USDC",
        name: "USDC",
        decimals: 6,
        amount: 20,
        units: "20000000",
      },
      {
        mint: COIN_MINT,
        symbol: "GLAS",
        name: "Glass Coin",
        decimals: 6,
        amount: 1000,
        units: "1000000000",
      },
    ],
    stakes: [],
    positions: [],
    multisigs: [],
    validators: [{ vote: VOTE, commission: 0 }],
    book: [{ name: "bob", address: BOB, kind: "person" }],
    offered: null,
    ...overrides,
  };
}
