import { expect, it } from "vitest";

import { guaranteeCount } from "./plan-steps";

it("counts the guarantees of every step, with a sentence that two steps share in both", () => {
  expect(guaranteeCount([{ guarantees: ["a", "b"] }, { guarantees: ["a"] }])).toBe(3);
});
