import { describe, expect, it } from "vitest";
import { fieldProblem } from "@/errors";

describe("fieldProblem", () => {
  it("names the fee payer field for the service's payer refusal", () => {
    expect(
      fieldProblem({ code: "invalidRequest", message: "a payer is not a base58 address" })
    ).toBe("Choose a fee payer with a base58 address.");
  });

  it("names no field for another refusal", () => {
    expect(fieldProblem({ code: "invalidRequest", message: "an unknown interface" })).toBeNull();
    expect(fieldProblem({ code: "simulationFailed", message: "a payer ran dry" })).toBeNull();
  });
});
