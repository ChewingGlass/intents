import type { Holding } from "@intents/command/model/holdings";
import { USDC_MINT as MINT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { actionWarning } from "@/model/action-warning";

const holding = (units: string): Holding => ({
  mint: MINT,
  symbol: "USDC",
  name: "USD Coin",
  decimals: 6,
  units,
  amount: Number(units) / 1e6,
});
const close = (holdings: Holding[]) =>
  actionWarning("solana.org/token.close", { mint: MINT }, holdings);

describe("actionWarning", () => {
  it("states the balance that a close burns", () => {
    expect(close([holding("1500000")])).toContain("burns the whole balance, 1.5 USDC");
    expect(close([holding("0")])).toBeNull();
    expect(close([])).toBeNull();
  });

  it("says that unstaked SOL needs a withdrawal later", () => {
    expect(actionWarning("solana.org/stake.deactivate", {}, [])).toContain("Withdraw it after");
    expect(actionWarning("solana.org/token.transfer", {}, [])).toBeNull();
  });
});
