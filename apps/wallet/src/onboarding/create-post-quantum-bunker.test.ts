import { base58, fromBase58, fromBase64, toBase64 } from "@sdp/intents-client/encoding";
import { ServiceError } from "@sdp/intents-client/service";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { BUNKER_PROGRAM } from "@/data";
import type { RelayedBunker } from "@/devnet/bunker";
import type { RawAccount } from "@/devnet/rpc";
import { createPostQuantumBunker } from "@/onboarding/create-post-quantum-bunker";
import { OWNER_WALLET_NAME } from "@/onboarding/owner-key";

const KEY_ACCOUNT = "KeyAccount1111111111111111111111111111111111";

const chain = vi.hoisted(() => ({
  keyAccount: null as RawAccount | null,
  registered: [] as { ownerKind: number; owner: string; publicKey: string }[],
  registerRefusal: null as Error | null,
  registrationSignature: "registered" as string | null,
  opens: [] as string[],
  createKeys: [] as string[],
  openFailures: 0,
  connectedAddress: null as string | null,
}));

vi.mock("@/devnet/config", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/config")>()),
  service: {
    registerOwnerKey: async (ownerKind: number, owner: string, publicKey: string) => {
      if (chain.registerRefusal !== null) throw chain.registerRefusal;

      chain.registered.push({ ownerKind, owner, publicKey });
      chain.keyAccount = completeKeyAccount();

      return { owner, keyAccount: KEY_ACCOUNT, signature: chain.registrationSignature };
    },
  },
}));

vi.mock("@/devnet/rpc", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/rpc")>()),
  accountInfo: async (address: string) => (address === KEY_ACCOUNT ? chain.keyAccount : null),
}));

vi.mock("@/devnet/bunker", () => ({ ownerKeyAccount: async () => KEY_ACCOUNT }));

vi.mock("@/devnet/create-key-open", () => ({
  openWithCreateKey: async (owner: { address: string }, createKey: { address: string }) => {
    chain.opens.push(owner.address);
    chain.createKeys.push(createKey.address);
    if (chain.openFailures > 0) {
      chain.openFailures--;
      throw new Error("the open did not land");
    }

    return { owner: owner.address } as unknown as RelayedBunker;
  },
}));

vi.mock("@/devnet/wallets", () => ({
  walletClient: { wallet: { getState: () => ({ wallets: [{ name: "Post-quantum key" }] }) } },
  connectWallet: async (wallet: { name: string }) => ({
    wallet: { name: wallet.name },
    kind: 1,
    identity: new Uint8Array(32),
    address: chain.connectedAddress,
    sign: async () => ({ signature: new Uint8Array(), signedMessage: new Uint8Array() }),
    signOwnTransaction: null,
  }),
}));

function completeKeyAccount(): RawAccount {
  return { owner: BUNKER_PROGRAM, lamports: 1, data: [toBase64(new Uint8Array(21_864)), "base64"] };
}

const base58Decoded = (address: string) => fromBase58(address).length;

const publicKey = new Uint8Array(1_312).fill(9);
const identity = new Uint8Array(32).fill(4);
const owner = base58(identity);

async function create(): Promise<number[]> {
  const steps: number[] = [];
  await createPostQuantumBunker({ identity, publicKey }, (step) => steps.push(step));

  return steps;
}

beforeEach(() => {
  chain.keyAccount = null;
  chain.registered = [];
  chain.registerRefusal = null;
  chain.registrationSignature = "registered";
  chain.opens = [];
  chain.createKeys = [];
  chain.openFailures = 0;
  chain.connectedAddress = owner;
});

describe("createPostQuantumBunker", () => {
  it("registers the key through the service, then opens the bunker as the key's wallet", async () => {
    expect(await create()).toEqual([0, 1]);

    expect(chain.registered).toHaveLength(1);
    expect(chain.registered[0]?.ownerKind).toBe(1);
    expect(chain.registered[0]?.owner).toBe(owner);
    expect(Array.from(fromBase64(chain.registered[0]?.publicKey ?? ""))).toEqual(
      Array.from(publicKey)
    );
    expect(chain.opens).toEqual([owner]);
  });

  it("skips the registration on a retry after the open failed", async () => {
    chain.openFailures = 1;
    await expect(create()).rejects.toThrow("the open did not land");

    expect(await create()).toEqual([0, 1]);
    expect(chain.registered).toHaveLength(1);
    expect(chain.opens).toEqual([owner, owner]);
  });

  it("opens each bunker with a new create key", async () => {
    await create();
    await create();

    expect(chain.createKeys).toHaveLength(2);
    expect(new Set(chain.createKeys).size).toBe(2);
    expect(chain.createKeys.every((address) => base58Decoded(address) === 32)).toBe(true);
  });

  it("registers a key account that is not complete", async () => {
    chain.keyAccount = {
      ...completeKeyAccount(),
      data: [toBase64(new Uint8Array(10_240)), "base64"],
    };

    await create();

    expect(chain.registered).toHaveLength(1);
  });

  it("goes on to the open when the service finds the key account complete", async () => {
    chain.registrationSignature = null;

    await create();

    expect(chain.opens).toEqual([owner]);
  });

  it("stops when the service finds another key in the key account", async () => {
    chain.registerRefusal = new ServiceError(409, "ownerKeyDiffers", "another key", null);

    await expect(create()).rejects.toThrow("another key");
    expect(chain.opens).toEqual([]);
  });

  it("stops at another refusal of the registration", async () => {
    chain.registerRefusal = new ServiceError(422, "relay", "the budget is exhausted", null);

    await expect(create()).rejects.toThrow("the budget is exhausted");
    expect(chain.opens).toEqual([]);
  });

  it(`refuses a ${OWNER_WALLET_NAME} wallet that holds another key`, async () => {
    chain.connectedAddress = base58(new Uint8Array(32).fill(5));

    await expect(create()).rejects.toThrow("holds another key");
    expect(chain.opens).toEqual([]);
  });
});
