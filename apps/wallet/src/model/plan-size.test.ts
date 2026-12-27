import { expect, it } from "vitest";

import { planSizeAdvice } from "@/model/plan-size";

const TOO_LONG =
  "the text is 1100 bytes, and the registry returns at most 1024. Plan fewer intents.";

it("names the step that made the plan too large", () => {
  expect(planSizeAdvice(TOO_LONG, 3)).toBe(
    `${TOO_LONG}\nStep 3 makes the plan too large for one text. Clear it and sign steps 1 to 2, then plan it in a new text.`
  );
  expect(planSizeAdvice(TOO_LONG, 2)).toContain("Clear it and sign step 1,");
});

it("keeps a refusal of one command, and any other refusal, as it is", () => {
  expect(planSizeAdvice(TOO_LONG, 1)).toBe(TOO_LONG);
  expect(planSizeAdvice("the vault holds too little SOL", 3)).toBe(
    "the vault holds too little SOL"
  );
});
