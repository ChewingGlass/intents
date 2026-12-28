import { describe, expect, it } from "vitest";

import { guaranteeCount, guaranteesByStep } from "./plan-steps";

describe("the guarantees of a plan by step", () => {
  it("gives every sentence to a plan of one step", () => {
    expect(guaranteesByStep(["a", "b"], [])).toEqual([["a", "b"]]);
  });

  it("gives each earlier step as many sentences as its own plan had", () => {
    const earlier = [{ guarantees: ["a", "b", "c"] }, { guarantees: ["d"] }];

    expect(guaranteesByStep(["A", "B", "C", "D", "E", "F"], earlier)).toEqual([
      ["A", "B", "C"],
      ["D"],
      ["E", "F"],
    ]);
  });

  it("keeps a sentence that two steps share in both steps", () => {
    const shared = "No other SOL or token leaves the vault";

    expect(guaranteesByStep([shared, "a", shared, "b"], [{ guarantees: [shared, "a"] }])).toEqual([
      [shared, "a"],
      [shared, "b"],
    ]);
  });

  it("counts the guarantees of every step", () => {
    expect(guaranteeCount([{ guarantees: ["a", "b"] }, { guarantees: ["a"] }])).toBe(3);
  });
});
