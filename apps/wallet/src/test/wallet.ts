// A wallet state for tests: a vault with SOL, USDC and a coin, one contact and one validator.

import { testContext } from "@intents/command/test/definitions";
import { BOB, COIN_MINT, USDC_MINT, VAULT, VOTE } from "@intents/command/test/wallet";
import type { WalletState } from "@/data";
import { OWNER_ED25519 } from "@/devnet/owner";
import type { RowCommands } from "@/RowActions";
import { SOL } from "@/tokens";

export function testWallet(overrides: Partial<WalletState> = {}): WalletState {
  return {
    vault: VAULT,
    owner: "FzXXuvKzowner1111111111111111111111111111111",
    ownerKind: OWNER_ED25519,
    ownerWallet: "Test key",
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
    earn: [],
    liquid: [],
    positions: [],
    positionTokens: new Set(),
    collectibles: [],
    multisigs: [],
    validators: [{ kind: "validator", name: "Validator vgcD…nWjG", vote: VOTE, commission: 0 }],
    book: [{ name: "bob", address: BOB, kind: "person" }],
    offered: null,
    ...overrides,
  };
}

/// The commands that a row starts, over the test wallet.
export function testRowCommands(onStart: RowCommands["onStart"]): RowCommands {
  return { context: { ...testContext(), wallet: testWallet() }, onStart };
}
