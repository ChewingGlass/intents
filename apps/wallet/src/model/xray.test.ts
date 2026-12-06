import { describe, expect, it } from "vitest";

import { SOL_MINT } from "@/tokens";
import { coveredGuarantees } from "./xray";

describe("coveredGuarantees", () => {
  const conditions = [
    { outflow: { from: "{inputs.owner}", mint: "{inputs.sell}", max: "{inputs.amount}" } },
    { invokesOnly: [SOL_MINT] },
  ];

  it("pairs each sentence with its postcondition and the check that covers it", () => {
    expect(coveredGuarantees(["At most 1 SOL leaves", "Calls only System"], conditions)).toEqual([
      { sentence: "At most 1 SOL leaves", condition: 0, coverage: "afterRun" },
      { sentence: "Calls only System", condition: 1, coverage: "rebuild" },
    ]);
  });

  it("gives null when the sentences do not line up with the postconditions", () => {
    expect(coveredGuarantees(["At most 1 SOL leaves"], conditions)).toBeNull();
  });
});
