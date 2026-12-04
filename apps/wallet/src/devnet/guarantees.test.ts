import type { InterfaceDefinition } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import { renderConditions } from "@/devnet/guarantees";
import { reserveFor } from "@/positions";
import { BOB, testWallet, VAULT } from "@/test/wallet";
import { SOL_MINT, TOKENS } from "@/tokens";

const TRANSFER: InterfaceDefinition = {
  id: "chewing.glass/token.transfer",
  version: "1.0.0",
  inputs: [
    { name: "from", type: "address", signer: true },
    { name: "to", type: "address" },
    { name: "mint", type: "mint" },
    { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } },
  ],
  outputs: [],
  display: "Send {inputs.amount} of {inputs.mint} to {inputs.to}",
  postConditions: [{ message: "{inputs.from} sends at most {inputs.amount} of {inputs.mint}" }],
};

describe("renderConditions", () => {
  it("names the vault, a contact and SOL, and shows the amount with SOL's decimals", () => {
    const conditions = [
      ...TRANSFER.postConditions,
      { message: "{inputs.to} receives at least {inputs.amount} of {inputs.mint}" },
    ];
    const inputs = { from: VAULT, to: BOB, mint: SOL_MINT, amount: "10000000" };

    expect(renderConditions(TRANSFER, conditions, { inputs, outputs: {} }, testWallet())).toEqual([
      "your vault sends at most 0.01 SOL",
      "bob receives at least 0.01 SOL",
    ]);
  });

  it("uses a token's own decimals and symbol", () => {
    const inputs = { from: VAULT, to: BOB, mint: TOKENS.USDC.mint, amount: "2500000" };

    expect(
      renderConditions(TRANSFER, TRANSFER.postConditions, { inputs, outputs: {} }, testWallet())
    ).toEqual(["your vault sends at most 2.5 USDC"]);
  });

  it("names an output in words when the page does not know it", () => {
    expect(
      renderConditions(
        TRANSFER,
        [{ message: "{inputs.from} receives {outputs.shareMint}" }],
        { inputs: { from: VAULT }, outputs: {} },
        testWallet()
      )
    ).toEqual(["your vault receives the share mint"]);
  });

  it("shows a share amount with the share mint that the page knows", () => {
    const withdraw: InterfaceDefinition = {
      ...TRANSFER,
      inputs: [
        { name: "owner", type: "address", signer: true },
        { name: "shares", type: "u64", display: { amount: { mint: "{outputs.shareMint}" } } },
      ],
    };
    const values = {
      inputs: { owner: VAULT, shares: "100000000" },
      outputs: { shareMint: reserveFor("SOL")?.collateralMint ?? "" },
    };

    expect(
      renderConditions(
        withdraw,
        [{ message: "{inputs.owner} sends at most {inputs.shares} of {outputs.shareMint}" }],
        values,
        testWallet()
      )
    ).toEqual(["your vault sends at most 100 kSOL"]);
  });
});
