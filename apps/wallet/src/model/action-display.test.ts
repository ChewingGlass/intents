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
