import { describe, expect, it } from "vitest";
import { renderedIntent } from "@/rendered";

describe("renderedIntent", () => {
  it("writes an amount from an earlier intent as words", () => {
    expect(
      renderedIntent({
        display: "Transfer {step 1 received} SOL to bob",
        guarantees: ["At most the SOL of {step 1 received} leaves alice"],
      })
    ).toEqual({
      display: "Transfer all of step 1's SOL to bob",
      guarantees: ["At most all of step 1's SOL leaves alice"],
    });
  });
});
