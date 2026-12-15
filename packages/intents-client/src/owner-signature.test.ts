import { describe, expect, it } from "vitest";

import { base58 } from "#/encoding";
import { signedFormWire } from "#/owner-signature";

const OWNER = new Uint8Array(32).fill(7);
const DOMAIN = new Uint8Array(32).fill(3);

describe("signedFormWire", () => {
  it("holds no bytes for the raw text", () => {
    expect(signedFormWire({ kind: "text" })).toEqual(new Uint8Array());
  });

  it("holds a v0 header: the version, the domain, the format and the signers", () => {
    const wire = signedFormWire({
      kind: "offchainV0",
      applicationDomain: base58(DOMAIN),
      format: 1,
      signers: [base58(OWNER)],
    });

    expect(wire).toEqual(Uint8Array.from([0, ...DOMAIN, 1, 1, ...OWNER]));
  });

  it("holds a v1 header: the version and the signers", () => {
    const other = new Uint8Array(32).fill(9);
    const wire = signedFormWire({ kind: "offchainV1", signers: [base58(OWNER), base58(other)] });

    expect(wire).toEqual(Uint8Array.from([1, 2, ...OWNER, ...other]));
  });
});
