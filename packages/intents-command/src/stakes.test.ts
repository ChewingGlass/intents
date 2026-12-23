// Which stake accounts the box and the rows offer, by the status of each.

import { describe, expect, it } from "vitest";

import { STAKE_KIND } from "#/model/live";
import type { StakeStatus } from "#/model/wallet";
import { rowActions } from "#/row-actions";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, COIN_MINT, USDC_MINT, VAULT, VOTE } from "#/test/wallet";

const ACCOUNTS: Record<StakeStatus, string> = {
  activating: BOB,
  active: COIN_MINT,
  deactivating: USDC_MINT,
  inactive: VAULT,
};

const context = testContext({
  stakes: [
    { account: ACCOUNTS.activating, vote: VOTE, amount: 1, status: "activating" },
    { account: ACCOUNTS.active, vote: VOTE, amount: 2, status: "active" },
    { account: ACCOUNTS.deactivating, vote: VOTE, amount: 3, status: "deactivating" },
    { account: ACCOUNTS.inactive, vote: VOTE, amount: 4, status: "inactive" },
  ],
});

const hint = (text: string) => hintAt(text, text.length, context);
const labels = (text: string) => hint(text).items.map((item) => item.label);

const stakeActions = (status: StakeStatus) =>
  rowActions(
    { kind: "position", address: ACCOUNTS[status], name: null, labelKind: STAKE_KIND },
    context
  )
    .map((offered) => offered.action.id)
    .filter((id) => id.startsWith("chewing.glass/stake."));

describe("stake accounts", () => {
  it("unstakes only a delegated stake and withdraws only an inactive one", () => {
    expect(labels("unstake ")).toEqual(["1 SOL with vgcD…nWjG", "2 SOL with vgcD…nWjG"]);
    expect(labels("withdraw stake ")).toEqual(["4 SOL with vgcD…nWjG"]);
    expect(hint("withdraw stake ").items[0]?.detail).toBe("ready to withdraw");
  });

  it("offers a row only the action that its status allows", () => {
    expect(stakeActions("active")).toEqual(["chewing.glass/stake.deactivate"]);
    expect(stakeActions("deactivating")).toEqual([]);
    expect(stakeActions("inactive")).toEqual(["chewing.glass/stake.withdraw"]);
  });

  it("finds the withdrawal by the words that people use for it", () => {
    for (const text of ["claim unst", "claim stake", "close stake"]) {
      expect(hint(text).items.map((item) => item.insert)).toContain("withdraw stake ");
    }
  });
});
