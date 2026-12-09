import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { describe, expect, it, vi } from "vitest";

import type { OwnerSigner } from "@/devnet/owner";
import { startSession } from "@/devnet/session";

const chain = vi.hoisted(() => ({ served: [] as string[] }));

vi.mock("@/devnet/ml-dsa-44-key-account", () => ({ mlDsa44KeyRegistered: async () => false }));

vi.mock("@/devnet/bunker", () => ({
  servedBunker: async (owner: string) => {
    chain.served.push(owner);
    throw new Error("the session read the bunker");
  },
  openFromWallet: async () => null,
  openThroughRelay: async () => null,
}));

const owner: OwnerSigner = {
  wallet: { name: "Post-quantum key" },
  kind: OWNER_ML_DSA_44,
  identity: new Uint8Array(32),
  address: "11111111111111111111111111111111",
  sign: async () => ({ signature: new Uint8Array(), signedMessage: new Uint8Array() }),
  signOwnTransaction: null,
};

describe("startSession", () => {
  it("refuses an ML-DSA-44 owner whose key the bunker program does not hold", async () => {
    const hooks = {
      onStep: () => undefined,
      onNeedsFunds: () => undefined,
      signal: new AbortController().signal,
    };

    await expect(startSession(owner, hooks)).rejects.toThrow(/has no registered key on devnet/);
    expect(chain.served).toEqual([]);
  });
});
