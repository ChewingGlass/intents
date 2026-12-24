import { base58 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { describe, expect, it } from "vitest";

import { guardTexts, parseGuardConfig } from "./scope-guard";

const TOKEN = base58(new Uint8Array(32).fill(7));

/// A config that caps SOL at 5 SOL in 60 seconds and `TOKEN` at 2.5% in an hour.
function guardConfig(): Uint8Array {
  const bytes = new Uint8Array(752);
  bytes.set([0x54, 0xec, 0x0b, 0xdd, 0x03, 0x17, 0x2f, 0x08]);
  bytes.set([1, 2, 1], 8);
  bytes.fill(7, 96, 128);
  const view = new DataView(bytes.buffer);
  view.setUint32(80, 60, true);
  view.setUint8(84, 1);
  view.setBigUint64(88, 5_000_000_000n, true);
  view.setUint32(128, 3600, true);
  view.setUint8(132, 2);
  view.setBigUint64(136, 250n, true);

  return bytes;
}

describe("the config of a scope guard", () => {
  it("reads as the cap of each token", () => {
    const config = parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data: guardConfig() });
    const sol = config.caps[0]?.mint ?? "";

    expect(guardTexts(config, new Map([[sol, 9]]))).toEqual([
      "At most 5 SOL leaves in 60 seconds.",
      `At most 2.5% of the ${TOKEN} leaves in 3600 seconds.`,
      "It refuses every other token.",
      "It sets a delay or a cooldown on 1 intent.",
    ]);
  });

  it("refuses an account of another program and an unknown mode", () => {
    const unknownMode = guardConfig();
    unknownMode[84] = 3;

    expect(() => parseGuardConfig({ owner: TOKEN, data: guardConfig() })).toThrow(/invalid/);
    expect(() => parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data: unknownMode })).toThrow(
      /invalid/
    );
  });
});
