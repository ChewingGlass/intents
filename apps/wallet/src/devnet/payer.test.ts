import { describe, expect, it } from "vitest";

import { payerTransaction } from "@/devnet/payer";

const SIGNATURE = new Uint8Array(64).fill(7);

describe("payerTransaction", () => {
  it("puts the signature after a v1 message", () => {
    const message = Uint8Array.from([0x81, 1, 2, 3]);
    const wire = payerTransaction(message, SIGNATURE);

    expect(wire.length).toBe(message.length + 64);
    expect([...wire.subarray(0, 4)]).toEqual([0x81, 1, 2, 3]);
    expect([...wire.subarray(4)]).toEqual([...SIGNATURE]);
  });

  it("puts the count and the signature before a legacy message", () => {
    const message = Uint8Array.from([1, 0, 0, 9]);
    const wire = payerTransaction(message, SIGNATURE);

    expect(wire[0]).toBe(1);
    expect([...wire.subarray(1, 65)]).toEqual([...SIGNATURE]);
    expect([...wire.subarray(65)]).toEqual([...message]);
  });
});
