import { NOTHING_OFFERED } from "@sdp/intents-command/model/offered";
import { COIN_MINT, VAULT } from "@sdp/intents-command/test/wallet";
import { describe, expect, it, vi } from "vitest";

import { readVault } from "@/devnet/vault";
import { listedHoldings } from "@/tokens";

/// The share token of a vault position.
const SHARES = COIN_MINT;

vi.mock("@/devnet/rpc", () => ({ LAMPORTS_PER_SOL: 1_000_000_000, lamports: async () => 0 }));
vi.mock("@/devnet/holdings", () => ({
  tokenBalances: async () => [{ mint: SHARES, amount: 10, units: 10n, decimals: 0 }],
}));
vi.mock("@/devnet/position-reads", () => ({
  placesOf: async () => [{ shareMint: SHARES }],
  valuePositions: async () => ({ earn: [], liquid: [], hidden: new Set([SHARES]) }),
  heldPositions: async () => [],
}));
vi.mock("@/devnet/stakes", () => ({ readStakes: async () => [] }));
vi.mock("@/devnet/collectibles", () => ({ readCollectibles: async () => [] }));
vi.mock("@/devnet/created", () => ({ createdAccounts: () => [] }));
vi.mock("@/devnet/token-names", () => ({
  tokenNames: async () => ({
    info: (mint: string, decimals: number) => ({
      mint,
      symbol: "kSOL",
      name: "Kamino SOL shares",
      decimals,
    }),
    collectibles: [],
  }),
}));

describe("the vault reading", () => {
  it("keeps a position's share token among the holdings, and lists it only as a position", async () => {
    const reading = await readVault(VAULT, NOTHING_OFFERED);
    const shares = reading.holdings.find((holding) => holding.mint === SHARES);

    expect(shares).toMatchObject({ symbol: "kSOL", amount: 10, units: "10" });
    expect(reading.positionTokens.has(SHARES)).toBe(true);
    expect(listedHoldings(reading.holdings, reading.positionTokens).map((one) => one.mint)).toEqual(
      ["11111111111111111111111111111111"]
    );
  });
});
