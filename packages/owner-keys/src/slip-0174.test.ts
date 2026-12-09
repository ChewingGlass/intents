import { ripemd160 } from "@noble/hashes/legacy.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, hexToBytes } from "@noble/hashes/utils.js";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import { describe, expect, it } from "vitest";

import { DerivationPath } from "#/path";
import { deriveNode, expandKeySeed, storedKeySeed } from "#/slip-0174";
import { SLIP_0174_ML_DSA_44_VECTORS } from "./slip-0174.vectors";

const fingerprintOf = (publicKey: Uint8Array): string =>
  bytesToHex(ripemd160(sha256(publicKey)).slice(0, 4));

describe("SLIP-0174 ML-DSA-44 test vectors", () => {
  for (const [index, vector] of SLIP_0174_ML_DSA_44_VECTORS.entries()) {
    describe(`vector ${index + 1}`, () => {
      const seed = hexToBytes(vector.seed);
      const publicKeys = vector.nodes.map((node) => {
        const keySeed = expandKeySeed(
          deriveNode(seed, "ML-DSA-44", DerivationPath.parse(node.path)),
          "ML-DSA-44"
        );
        return ml_dsa44.keygen(keySeed).publicKey;
      });

      for (const [nodeIndex, node] of vector.nodes.entries()) {
        it(`matches ${node.path}`, () => {
          const hardened = deriveNode(seed, "ML-DSA-44", DerivationPath.parse(node.path));
          const keySeed = expandKeySeed(hardened, "ML-DSA-44");
          const publicKey = publicKeys[nodeIndex] ?? new Uint8Array();
          const parentPublicKey = publicKeys[nodeIndex - 1];

          expect(bytesToHex(hardened.chainCode)).toBe(node.chainCode);
          expect(bytesToHex(hardened.key)).toBe(node.privateKey);
          expect(bytesToHex(keySeed)).toBe(node.keySeed);
          expect(bytesToHex(sha256(publicKey))).toBe(node.publicKeySha256);
          expect(parentPublicKey === undefined ? "00000000" : fingerprintOf(parentPublicKey)).toBe(
            node.fingerprint
          );
        });
      }
    });
  }

  it("covers seven nodes", () => {
    expect(SLIP_0174_ML_DSA_44_VECTORS.flatMap((vector) => vector.nodes)).toHaveLength(7);
  });
});

describe("master node", () => {
  it("refuses a seed outside 16 to 64 bytes", () => {
    const path = DerivationPath.parse("m");

    expect(() => deriveNode(new Uint8Array(15), "ML-DSA-44", path)).toThrow(RangeError);
    expect(() => deriveNode(new Uint8Array(65), "ML-DSA-44", path)).toThrow(RangeError);
  });
});

describe("storedKeySeed", () => {
  it("accepts the seed length of the algorithm and keeps the same bytes", () => {
    const bytes = new Uint8Array(32).fill(7);

    expect(storedKeySeed(bytes, "ML-DSA-44")).toBe(bytes);
  });

  it("refuses another length", () => {
    expect(() => storedKeySeed(new Uint8Array(31), "ML-DSA-44")).toThrow(RangeError);
    expect(() => storedKeySeed(new Uint8Array(33), "ML-DSA-44")).toThrow(RangeError);
  });
});
