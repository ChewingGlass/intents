import type { Holding } from "@intents/command/model/holdings";
import { describe, expect, it } from "vitest";

import { cancelRefund } from "@/model/cancel-refund";
import { SOL_MINT } from "@/tokens";

const sol = (units: string): Holding[] => [
  { mint: SOL_MINT, symbol: "SOL", name: "Solana", decimals: 9, amount: 0, units },
];
const TEXT =
  "cancel the schedule\n\nRelay: 0.000005 SOL to A3oZgzSpuCm6sKnGWpURQc8vLdxrWGmWRVg4S9cVhWPx\n";

describe("cancelRefund", () => {
  it("adds the relay fee back to the change in SOL", () => {
    expect(cancelRefund(sol("32256950"), sol("32831325"), TEXT)).toBe(579_375n);
  });

  it("knows no refund until the refresh shows a change", () => {
    expect(cancelRefund(sol("32256950"), sol("32256950"), TEXT)).toBeNull();
  });

  it("knows no refund when the bunker lost SOL", () => {
    expect(cancelRefund(sol("32256950"), sol("32200000"), TEXT)).toBeNull();
  });
});
