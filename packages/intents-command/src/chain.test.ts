import { describe, expect, it } from "vitest";

import { chainSources, type PlanMember } from "#/chain";
import { definition } from "#/test/definitions";

const SOL = "11111111111111111111111111111111";
const USDC = "Vote111111111111111111111111111111111111111";
const OWNER = "Stake11111111111111111111111111111111111111";

const swapTo = (buy: string): PlanMember => ({
  definition: definition("chewing.glass/token.swap"),
  inputs: {
    owner: OWNER,
    sell: buy === SOL ? USDC : SOL,
    buy,
    amount: { decimal: "20" },
    minOut: { decimal: "0.1" },
  },
});
const stake: PlanMember = {
  definition: definition("chewing.glass/stake.delegate"),
  inputs: { owner: OWNER, validator: OWNER },
};
const send = (mint: string): PlanMember => ({
  definition: definition("chewing.glass/token.transfer"),
  inputs: { from: OWNER, to: OWNER, mint },
});

describe("chainSources", () => {
  it("offers what a swap buys to a stake of the same mint, with the swap's minimum", () => {
    expect(chainSources([swapTo(SOL)], stake, "amount")).toEqual([
      {
        from: { intent: 0, output: "received" },
        mint: SOL,
        minimum: { decimal: "0.1" },
        planning: false,
      },
    ]);
  });

  it("offers the outputs of a step that has no plan yet, as planning", () => {
    const planning = { ...swapTo(SOL), inputs: {}, planning: true as const };

    expect(chainSources([planning], stake, "amount")).toEqual([
      { from: { intent: 0, output: "received" }, mint: null, minimum: undefined, planning: true },
    ]);
  });

  it("offers nothing of another mint", () => {
    expect(chainSources([swapTo(USDC)], stake, "amount")).toEqual([]);
    expect(chainSources([swapTo(USDC)], send(SOL), "amount")).toEqual([]);
  });

  it("offers every output while the later intent names no mint", () => {
    const collect: PlanMember = {
      definition: definition("chewing.glass/liquidity.collect"),
      inputs: { tokenA: SOL, tokenB: USDC, minA: "1", minB: "2" },
    };

    const outputs = (later: PlanMember) =>
      chainSources([collect], later, "amount").map((source) => source.from.output);

    expect(outputs(send(""))).toEqual(["receivedA", "receivedB"]);
    expect(outputs(send(USDC))).toEqual(["receivedB"]);
  });

  it("offers an output whose mint only the implementation knows, and no decrease", () => {
    const deposit: PlanMember = {
      definition: definition("chewing.glass/vault.deposit"),
      inputs: { asset: USDC, amount: "5", minShares: "4" },
    };

    expect(chainSources([deposit], send(USDC), "amount")).toEqual([
      { from: { intent: 0, output: "sharesMinted" }, mint: null, minimum: "4", planning: false },
    ]);
  });

  it("offers an output only for the mint that the plan answered", () => {
    const deposit: PlanMember = {
      definition: definition("chewing.glass/vault.deposit"),
      inputs: { asset: USDC, amount: "5", minShares: "4" },
      measuredMints: [{ output: "sharesMinted", mint: SOL }],
    };

    expect(chainSources([deposit], send(USDC), "amount")).toEqual([]);
    expect(chainSources([deposit], send(SOL), "amount")).toEqual([
      { from: { intent: 0, output: "sharesMinted" }, mint: SOL, minimum: "4", planning: false },
    ]);
  });

  it("offers an output once", () => {
    const reader: PlanMember = {
      ...stake,
      inputs: { ...stake.inputs, amount: { from: { intent: 0, output: "received" } } },
    };

    expect(chainSources([swapTo(SOL), reader], stake, "amount")).toEqual([]);
    expect(chainSources([swapTo(SOL)], reader, "amount")).toHaveLength(1);
  });

  it("offers nothing to an amount that no outflow bounds", () => {
    expect(chainSources([swapTo(SOL)], swapTo(SOL), "minOut")).toEqual([]);
  });
});
