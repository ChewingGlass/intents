import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { OwnerSigner } from "@/devnet/owner";
import { type Funding, startSession } from "@/devnet/session";

const chain = vi.hoisted(() => ({
  served: [] as string[],
  events: [] as string[],
  opened: false,
  owned: [] as { bunker: string }[],
  vaultLamports: 0n,
}));

vi.mock("@/devnet/ml-dsa-44-key-account", () => ({ mlDsa44KeyRegistered: async () => false }));

vi.mock("@/devnet/kept-keys", () => ({ forgetKeyPair: async () => undefined }));

vi.mock("@/devnet/create-key", () => ({
  keptCreateKey: async () => ({ address: "create-key", sign: async () => new Uint8Array(64) }),
  forgetCreateKey: async () => {
    chain.events.push("create key deleted");
  },
}));

vi.mock("@/devnet/verifier", () => ({
  ownedBunkers: async () => chain.owned,
  bunkerAddresses: async () => ({ bunker: "bunker", vaultIndex: 0, vault: "vault" }),
}));

vi.mock("@/devnet/rpc", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/rpc")>()),
  lamports: async () => chain.vaultLamports,
  sleep: async () => undefined,
}));

vi.mock("@/devnet/bunker", () => ({
  servedBunker: async (bunker: string) => {
    chain.served.push(bunker);
    return { bunker, vault: "vault", opened: chain.opened, walletRegistered: chain.opened };
  },
  openFromWallet: async () => null,
  openThroughRelay: async () => {
    chain.events.push("opened through the relay");
    chain.opened = true;
    chain.vaultLamports = 0n;

    return { bunker: "bunker", vault: "vault", opened: true, walletRegistered: true };
  },
}));

const owner: OwnerSigner = {
  wallet: { name: "Post-quantum key" },
  kind: OWNER_ML_DSA_44,
  identity: new Uint8Array(32),
  address: "11111111111111111111111111111111",
  sign: async () => ({ signature: new Uint8Array(), signedMessage: new Uint8Array() }),
  signOwnTransaction: null,
};

const hooksOf = (funding: Funding[]) => ({
  onStep: () => undefined,
  onNeedsFunds: (needed: Funding) => {
    chain.events.push(`asked for ${needed.kind} funds`);
    funding.push(needed);
    chain.vaultLamports = 1_000_000_000n;
  },
  signal: new AbortController().signal,
});

beforeEach(() => {
  chain.served = [];
  chain.events = [];
  chain.opened = false;
  chain.owned = [];
  chain.vaultLamports = 0n;
});

describe("startSession", () => {
  it("refuses an ML-DSA-44 owner whose key the bunker program does not hold", async () => {
    await expect(startSession(owner, hooksOf([]))).rejects.toThrow(
      /has no registered key on devnet/
    );
    expect(chain.served).toEqual([]);
  });

  it("opens a new bunker before it shows the vault's deposit address", async () => {
    const funding: Funding[] = [];

    await startSession({ ...owner, kind: OWNER_ED25519 }, hooksOf(funding));

    expect(chain.events).toEqual([
      "opened through the relay",
      "create key deleted",
      "asked for faucet funds",
    ]);
    expect(funding).toMatchObject([{ kind: "faucet", vault: "vault" }]);
  });

  it("shows the deposit address of a bunker that was already open", async () => {
    chain.opened = true;
    chain.owned = [{ bunker: "bunker" }];

    await startSession({ ...owner, kind: OWNER_ED25519 }, hooksOf([]));

    expect(chain.events).toEqual(["create key deleted", "asked for faucet funds"]);
  });
});
