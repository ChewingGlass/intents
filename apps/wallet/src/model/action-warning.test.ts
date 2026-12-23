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
  actionWarning("chewing.glass/token.close", { mint: MINT }, holdings);

describe("actionWarning", () => {
  it("states the balance that a close burns", () => {
    expect(close([holding("1500000")])).toContain("burns the whole balance, 1.5 USDC");
    expect(close([holding("0")])).toBeNull();
    expect(close([])).toBeNull();
  });

  it("says that unstaked SOL has no way out yet", () => {
    expect(actionWarning("chewing.glass/stake.deactivate", {}, [])).toContain(
      "No action withdraws"
    );
    expect(actionWarning("chewing.glass/token.transfer", {}, [])).toBeNull();
  });
});
