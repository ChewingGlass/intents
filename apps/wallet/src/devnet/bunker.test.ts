import { base58 } from "@sdp/intents-client/encoding";
import { describe, expect, it } from "vitest";

import { openArgs } from "@/devnet/bunker";

const filled = (length: number, byte: number) => new Uint8Array(length).fill(byte);
const u32 = (value: number) => [value & 0xff, (value >> 8) & 0xff, 0, 0];

describe("openArgs", () => {
  const owner = base58(filled(32, 3));
  const signature = filled(64, 7);

  it("writes the owner, its kind, the envelope and the signature as `OpenArgs` reads them", () => {
    const signer = base58(filled(32, 5));
    const args = openArgs(owner, {
      ownerKind: 0,
      signature: base58(signature),
      signedForm: { kind: "offchainV1", signers: [signer] },
    });

    expect([...args]).toEqual([
      ...filled(32, 3),
      0,
      ...u32(34),
      1,
      1,
      ...filled(32, 5),
      0,
      ...u32(64),
      ...signature,
    ]);
  });

  it("writes an empty envelope for the raw text", () => {
    const args = openArgs(owner, {
      ownerKind: 1,
      signature: base58(signature),
      signedForm: { kind: "text" },
    });

    expect([...args]).toEqual([...filled(32, 3), 1, ...u32(0), 1, ...u32(64), ...signature]);
  });
});
