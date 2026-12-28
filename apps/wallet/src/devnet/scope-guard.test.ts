import { base58 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { describe, expect, it } from "vitest";

import { guardTexts, parseGuardConfig } from "./scope-guard";

const TOKEN = base58(new Uint8Array(32).fill(7));
const DOCUMENT_OFFSET = 20;
const MINTS_AT = 60;
const MINT_LENGTH = 48;

/// A config account that caps SOL at 5 SOL in 60 seconds and `TOKEN` at 2.5% in an hour, with one
/// timing and `unlisted` for every other mint.
function guardConfig(unlisted = 0): Uint8Array {
  const documentLength = MINTS_AT + 2 * MINT_LENGTH + 40;
  const bytes = new Uint8Array(DOCUMENT_OFFSET + documentLength);
  const view = new DataView(bytes.buffer);
  bytes.set([0x02, 0x13, 0x8d, 0x0b, 0x47, 0x6a, 0xd3, 0xa6]);
  view.setUint32(16, documentLength, true);

  const document = new DataView(bytes.buffer, DOCUMENT_OFFSET);
  bytes.set([0x49, 0x4e, 0x54, 0x4e, 1, 5], DOCUMENT_OFFSET);
  bytes.set([2, unlisted], DOCUMENT_OFFSET + 8);
  document.setUint16(50, MINTS_AT, true);
  document.setUint8(52, 2);
  document.setUint16(53, MINTS_AT + 2 * MINT_LENGTH, true);
  document.setUint8(55, 1);

  const sol = MINTS_AT;
  document.setUint32(sol + 32, 60, true);
  document.setUint8(sol + 36, 1);
  document.setBigUint64(sol + 40, 5_000_000_000n, true);
  const token = MINTS_AT + MINT_LENGTH;
  bytes.fill(7, DOCUMENT_OFFSET + token, DOCUMENT_OFFSET + token + 32);
  document.setUint32(token + 32, 3600, true);
  document.setUint8(token + 36, 2);
  document.setBigUint64(token + 40, 250n, true);

  return bytes;
}

describe("the config of a scope guard", () => {
  it("reads as the cap of each token", () => {
    const config = parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data: guardConfig() });
    const sol = config.caps[0]?.mint ?? "";

    expect(guardTexts(config, new Map([[sol, 9]]))).toEqual([
      "At most 5 SOL leaves in 60 seconds.",
      `At most 2.5% of the ${TOKEN} leaves in 3600 seconds.`,
      "It blocks every other token.",
      "It sets a delay or a cooldown on 1 action.",
    ]);
  });

  it("says when every other token may leave without a limit", () => {
    const config = parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data: guardConfig(1) });

    expect(guardTexts(config, new Map())).toContain("Every other token may leave without a limit.");
  });

  it("refuses an account of another program, an unknown mode and a short tail", () => {
    const unknownMode = guardConfig();
    unknownMode[DOCUMENT_OFFSET + MINTS_AT + 36] = 3;
    const unknownUnlisted = guardConfig(2);
    const short = guardConfig().subarray(0, DOCUMENT_OFFSET + MINTS_AT);

    expect(() => parseGuardConfig({ owner: TOKEN, data: guardConfig() })).toThrow(/invalid/);
    for (const data of [unknownMode, unknownUnlisted, short])
      expect(() => parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data })).toThrow(/invalid/);
  });
});
