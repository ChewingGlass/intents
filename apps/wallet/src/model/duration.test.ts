import { describe, expect, it } from "vitest";

import { durationWords, remainingWords } from "@/model/duration";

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

describe("remainingWords", () => {
  it.each([
    [0.2, "1 second"],
    [25, "25 seconds"],
    [250, "4 minutes 10 seconds"],
    [10_800, "3 hours"],
    [11_045, "3 hours 4 minutes"],
  ])("writes %d seconds left as %s", (seconds, words) => {
    expect(remainingWords(seconds)).toBe(words);
  });
});
