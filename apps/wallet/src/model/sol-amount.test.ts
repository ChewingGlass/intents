import { describe, expect, it } from "vitest";

import { lamportsOf } from "@/model/sol-amount";

describe("lamportsOf", () => {
  it.each(["", " ", ".", "-", "0", "0.", "1.0000000001", "1e3", "abc"])(
    "answers null for %j",
    (text) => {
      expect(lamportsOf(text)).toBeNull();
    }
  );

  it.each([
    ["1", "1000000000"],
    ["1.", "1000000000"],
    [".5", "500000000"],
    ["0.000000001", "1"],
  ])("reads %j", (text, lamports) => {
    expect(lamportsOf(text)).toBe(lamports);
  });
});
