import { describe, expect, it } from "vitest";

import { actionDisplay } from "@/model/action-display";

describe("actionDisplay", () => {
  it("fills each input in the form that the service prints", () => {
    const definition = { display: "Label {inputs.addresses} as {inputs.labels}" };

    expect(actionDisplay(definition, { addresses: ["A1", "B2"], labels: ["Alice", "Bob"] })).toBe(
      "Label A1, B2 as Alice, Bob"
    );
    expect(
      actionDisplay(
        { display: "Send {inputs.amount} {inputs.mint}" },
        { amount: { decimal: "1.5" } }
      )
    ).toBe("Send 1.5 …");
  });
});

describe("an amount in base units", () => {
  it("reads in the decimals of its mint", () => {
    const definition = {
      display: "Send {inputs.amount} {inputs.mint} to {inputs.to}",
      inputs: [
        { name: "mint", type: "mint" },
        { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } },
        { name: "to", type: "address" },
      ],
    };
    const inputs = { mint: "SOL", amount: "100000000", to: "B" };

    expect(actionDisplay(definition, inputs, (mint) => (mint === "SOL" ? 9 : undefined))).toBe(
      "Send 0.1 SOL to B"
    );
    expect(actionDisplay(definition, inputs)).toBe("Send 100000000 SOL to B");
  });
});
