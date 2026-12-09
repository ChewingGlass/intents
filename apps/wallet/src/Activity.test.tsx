import { describe, expect, it } from "vitest";

import { intentKey } from "@/Activity";

describe("intentKey", () => {
  it("gives two intents of one transaction that fail to decode alike their own keys", () => {
    const failed = { decodeError: "the builder result does not parse" };
    const keys = [failed, failed].map((intent, index) => intentKey(intent, index));

    expect(new Set(keys).size).toBe(2);
  });
});
