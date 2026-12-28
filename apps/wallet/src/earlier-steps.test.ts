import type { PlanMember } from "@intents/command/chain";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { definition } from "@intents/command/test/definitions";
import { BOB, USDC_MINT } from "@intents/command/test/wallet";
import { expect, it, vi } from "vitest";

import { addedHoldings } from "@/earlier-steps";
import { testWallet } from "@/test/wallet";

/// A mint that no input of the step states and that the vault does not hold.
const SHARES = BOB;

vi.mock("@/devnet/command-service", () => ({ commandService: { mintDecimals: async () => 6 } }));

const deposit = (measuredMints: PlanMember["measuredMints"]): PlanMember => ({
  definition: definition("chewing.glass/vault.deposit"),
  inputs: { asset: USDC_MINT, amount: "5", minShares: "4" },
  measuredMints,
});
const offered = {
  ...NOTHING_OFFERED,
  labels: [{ organization: "test", kind: "mint", address: SHARES, label: "SHARE" }],
};

it("holds the token of a measured output that only the plan names", async () => {
  const { holdings } = testWallet();
  const planned = deposit([{ output: "sharesMinted", mint: SHARES }]);

  expect(await addedHoldings(planned, holdings, offered as never)).toEqual([
    expect.objectContaining({ mint: SHARES, decimals: 6, amount: 0, units: "0" }),
  ]);
  expect(await addedHoldings(deposit([]), holdings, NOTHING_OFFERED)).toEqual([]);
});
