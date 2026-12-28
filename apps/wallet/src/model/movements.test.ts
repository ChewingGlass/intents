import { definition } from "@intents/command/test/definitions";
import { VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { SOL_MINT } from "@/tokens";
import { measuredAmount, movementsOf, withPlannedMints } from "./movements";

// biome-ignore lint/security/noSecrets: a public devnet address.
const USDC = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
// biome-ignore lint/security/noSecrets: a public devnet address.
const SHARES = "EgnW7FZoiiRcZDEkRweBf3NPz3HkVDQ7TBLu4eiJ6s8a";

describe("movementsOf", () => {
  it("reads what the actor gives and gets from the outflow and inflow checks", () => {
    const swap = definition("chewing.glass/token.swap");
    const inputs = {
      owner: VAULT,
      sell: SOL_MINT,
      buy: USDC,
      amount: { decimal: "0.001" },
      minOut: "22297",
    };
    expect(movementsOf(swap, inputs, VAULT)).toEqual([
      {
        direction: "gives",
        condition: 0,
        mintReference: "{inputs.sell}",
        mint: SOL_MINT,
        amountReference: "{inputs.amount}",
        bound: { kind: "decimal", text: "0.001" },
      },
      {
        direction: "gets",
        condition: 1,
        mintReference: "{inputs.buy}",
        mint: USDC,
        amountReference: "{inputs.minOut}",
        bound: { kind: "units", units: 22297n, decimals: null },
      },
    ]);
  });

  it("takes a new coin's decimals from the input that states them", () => {
    const create = definition("chewing.glass/token.create");
    const inputs = { creator: VAULT, mint: SHARES, supply: "1000000000", maxCost: "2000000" };
    const bounds = (stated: Record<string, unknown>) =>
      movementsOf(create, { ...inputs, ...stated }, VAULT).map((movement) => movement.bound);
    const rent = { kind: "units", units: 2000000n, decimals: null };

    expect(bounds({})).toEqual([rent, { kind: "units", units: 1000000000n, decimals: 6 }]);
    expect(bounds({ decimals: 2 })).toEqual([
      rent,
      { kind: "units", units: 1000000000n, decimals: 2 },
    ]);
  });

  it("shows no movement for an outflow bounded at zero", () => {
    const collect = definition("chewing.glass/liquidity.collect");
    const inputs = {
      owner: VAULT,
      position: SHARES,
      tokenA: SOL_MINT,
      tokenB: USDC,
      minA: "1",
      minB: "2",
    };
    const directions = movementsOf(collect, inputs, VAULT).map((movement) => movement.direction);
    expect(directions).toEqual(["gets", "gets"]);
  });

  it("shows nothing for another party, or for an action with no flow checks", () => {
    const send = definition("chewing.glass/token.transfer");
    expect(movementsOf(send, { from: USDC, mint: SOL_MINT, amount: "1" }, VAULT)).toEqual([]);
    expect(movementsOf(definition("chewing.glass/labels.add"), { owner: VAULT }, VAULT)).toEqual(
      []
    );
  });

  it("leaves an output's mint unknown, and finds what the measured outputs report for it", () => {
    const deposit = definition("chewing.glass/vault.deposit");
    const inputs = { owner: VAULT, asset: SOL_MINT, amount: { decimal: "0.01" }, minShares: "900" };
    const gets = movementsOf(deposit, inputs, VAULT)[1];
    expect(gets?.mint).toBeNull();
    if (gets === undefined) return;

    const shares = { amount: "950", decimals: 6, uiAmountString: "0.00095", mint: SHARES };
    expect(measuredAmount(gets, deposit, { sharesMinted: shares })).toEqual({
      units: 950n,
      decimals: 6,
      mint: SHARES,
    });
    expect(measuredAmount(gets, deposit, {})).toBeNull();
  });

  it("takes an output's mint from the mint that the plan states for its measured output", () => {
    const deposit = definition("chewing.glass/vault.deposit");
    const inputs = { owner: VAULT, asset: USDC, amount: { decimal: "0.01" }, minShares: "900" };
    const movements = movementsOf(deposit, inputs, VAULT);
    const mints = (landed: { output: string; mint: string }[]) =>
      withPlannedMints(movements, deposit, landed).map((movement) => movement.mint);

    expect(mints([{ output: "sharesMinted", mint: SHARES }])).toEqual([USDC, SHARES]);
    expect(mints([{ output: "assetsDeposited", mint: USDC }])).toEqual([USDC, null]);
    expect(mints([])).toEqual([USDC, null]);
  });
});
