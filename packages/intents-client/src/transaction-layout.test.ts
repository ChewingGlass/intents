import { describe, expect, it } from "vitest";

import { signerAddresses, withBlockhash } from "./transaction-layout";

const BLOCKHASH = new Uint8Array(32).fill(5);

describe("withBlockhash", () => {
  it("replaces the blockhash after the keys of a legacy message", () => {
    const keys = new Uint8Array(64).fill(7);
    const message = Uint8Array.from([1, 0, 1, 2, ...keys, ...new Uint8Array(32).fill(9), 0]);
    const changed = withBlockhash(message, BLOCKHASH);

    expect([...changed.subarray(68, 100)]).toEqual([...BLOCKHASH]);
    expect([...changed.subarray(0, 68)]).toEqual([...message.subarray(0, 68)]);
    expect(changed[100]).toBe(0);
    expect(message[68]).toBe(9);
  });

  it("replaces the blockhash after the prefix of a v0 message", () => {
    const message = Uint8Array.from([
      0x80,
      1,
      0,
      0,
      1,
      ...new Uint8Array(32).fill(7),
      ...new Uint8Array(32).fill(9),
    ]);

    expect([...withBlockhash(message, BLOCKHASH).subarray(37, 69)]).toEqual([...BLOCKHASH]);
  });

  it("replaces the blockhash after the config mask of a v1 message and keeps its signers", () => {
    const message = Uint8Array.from([
      0x81,
      1,
      0,
      0,
      0,
      0,
      0,
      0,
      ...new Uint8Array(32).fill(9),
      1,
      0,
      ...new Uint8Array(32).fill(7),
    ]);
    const changed = withBlockhash(message, BLOCKHASH);

    expect([...changed.subarray(8, 40)]).toEqual([...BLOCKHASH]);
    expect(signerAddresses(changed)).toEqual(signerAddresses(message));
  });

  it("refuses a blockhash of another length", () => {
    expect(() => withBlockhash(new Uint8Array(80), new Uint8Array(31))).toThrow();
  });
});
