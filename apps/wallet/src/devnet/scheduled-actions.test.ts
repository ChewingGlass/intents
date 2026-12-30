import { describe, expect, it } from "vitest";

import { statedValueOf } from "@/devnet/scheduled-actions";

const TAG = [0x95, 0xcb, 0xe5, 0xd1, 0x2f, 0x33, 0xdd, 0xce];

describe("statedValueOf", () => {
  it("reads the stated action of the guard's schedule instruction", () => {
    const data = Uint8Array.from([...TAG, 3, 0, 0, 0, 7, 8, 9, 0]);

    expect([...(statedValueOf(data) ?? [])]).toEqual([7, 8, 9]);
  });

  it("reads nothing from another instruction or from cut data", () => {
    expect(statedValueOf(Uint8Array.from([1, ...TAG.slice(1), 3, 0, 0, 0, 7, 8, 9]))).toBeNull();
    expect(statedValueOf(Uint8Array.from([...TAG, 3, 0, 0, 0, 7, 8]))).toBeNull();
    expect(statedValueOf(Uint8Array.from(TAG))).toBeNull();
  });
});
