import { describe, expect, it } from "vitest";
import { displayTitle, displayWords } from "./display-words";

describe("displayWords", () => {
  it("writes an earlier step's amount as words in a display and in a guarantee", () => {
    expect(displayWords("transfer {step 1 sharesMinted} SOL to bob")).toBe(
      "transfer all of step 1's SOL to bob"
    );
    expect(displayWords("add {step 2 receivedB} of SOL")).toBe("add all of step 2's SOL");
    expect(displayWords("At most the SOL of {step 1 received} leaves bob")).toBe(
      "At most all of step 1's SOL leaves bob"
    );
  });

  it("writes one unit of time in the singular, wherever the display has it", () => {
    expect(displayWords("Loosening waits 1 hours, then 1 days")).toBe(
      "Loosening waits 1 hour, then 1 day"
    );
    expect(displayWords("Loosening waits 21 hours or 0.1 days")).toBe(
      "Loosening waits 21 hours or 0.1 days"
    );
  });
});

describe("displayTitle", () => {
  it("joins the steps", () => {
    const delay = (hours: number) => `Set the loosening delay of scope Main to ${hours} hours`;

    expect(displayTitle([delay(1), delay(21)])).toBe(
      "Set the loosening delay of scope Main to 1 hour; Set the loosening delay of scope Main to 21 hours"
    );
  });
});
