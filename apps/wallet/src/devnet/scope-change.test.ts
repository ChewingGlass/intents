// @vitest-environment jsdom
import { base58, toBase64 } from "@intents/client/encoding";
import { describe, expect, it } from "vitest";

import { REGISTRY } from "./registry-labels";
import { changeWindow, parsePendingChange, readinessAt } from "./scope-change";

function changeAccount(digestByte: number): Uint8Array {
  const bytes = new Uint8Array(56);
  bytes.set([122, 192, 219, 243, 246, 89, 144, 162, 1]);
  bytes.fill(digestByte, 16, 48);
  new DataView(bytes.buffer).setBigUint64(48, 1_000_000n, true);

  return bytes;
}

describe("the pending change of a scope", () => {
  it("reads the digest and the time, and reads an empty digest as none", () => {
    expect(parsePendingChange({ owner: REGISTRY, data: changeAccount(7) })).toEqual({
      digest: toBase64(new Uint8Array(32).fill(7)),
      recordedAt: 1_000_000,
    });
    expect(parsePendingChange({ owner: REGISTRY, data: changeAccount(0) })).toBeNull();
  });

  it("refuses an account of another program or another shape", () => {
    const owner = base58(new Uint8Array(32).fill(9));

    expect(() => parsePendingChange({ owner, data: changeAccount(7) })).toThrow();
    expect(() =>
      parsePendingChange({ owner: REGISTRY, data: changeAccount(7).slice(0, 55) })
    ).toThrow();
  });

  it("is ready for one delay after the delay", () => {
    const window = changeWindow({ digest: "", recordedAt: 0 }, 2);

    expect(readinessAt(window, 7_199)).toBe("waiting");
    expect(readinessAt(window, 7_200)).toBe("ready");
    expect(readinessAt(window, 14_400)).toBe("expired");
  });
});
