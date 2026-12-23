import { describe, expect, it } from "vitest";

import { durationWords } from "@/model/duration";

describe("durationWords", () => {
  it.each([
    [0, "0 seconds"],
    [1, "1 second"],
    [90, "1 minute 30 seconds"],
    [3_600, "1 hour"],
    [176_400, "2 days 1 hour"],
  ])("writes %i seconds as %s", (seconds, words) => {
    expect(durationWords(seconds)).toBe(words);
  });
});
