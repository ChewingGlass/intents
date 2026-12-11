import { base58, toBase64 } from "@sdp/intents-client/encoding";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { BUNKER_PROGRAM } from "@/data";
import { readBunkerState, readOwnerRotation } from "@/devnet/bunker-state";
import { hash, utf8 } from "@/devnet/bytes";
import type { RawAccount } from "@/devnet/rpc";

const chain = vi.hoisted(() => ({ account: null as RawAccount | null }));

vi.mock("@/devnet/rpc", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/rpc")>()),
  accountInfo: async () => chain.account,
}));

const HEADER_LEN = 431;
const OWNER = new Uint8Array(32).fill(7);
const identity = { bunker: "bunker", vault: "vault" };

/// A `BunkerV1` account at the offsets of `bunker-text`: owner, version, kind, epoch, scope mode,
/// maximum age, then the scope entry count.
async function bunkerBytes(entryCount = 0): Promise<Uint8Array> {
  const data = new Uint8Array(8 + HEADER_LEN + 4 + entryCount * 128);
  data.set((await hash(utf8("account:BunkerV1"))).subarray(0, 8), 0);
  data.set(OWNER, 8);
  data[40] = 1;
  data[41] = 1;
  data.set(new Uint8Array(32).fill(9), 42);
  data[331] = 1;
  new DataView(data.buffer).setUint32(332, 300, true);
  new DataView(data.buffer).setUint32(8 + HEADER_LEN, entryCount, true);

  return data;
}

const accountOf = (data: Uint8Array): RawAccount => ({
  owner: BUNKER_PROGRAM,
  lamports: 1,
  data: [toBase64(data), "base64"],
});

beforeEach(() => {
  chain.account = null;
});

describe("readBunkerState", () => {
  it("reads the epoch and the scope of a bunker with the 431-byte header", async () => {
    chain.account = accountOf(await bunkerBytes());

    const state = await readBunkerState(identity, base58(OWNER));

    expect(state.epoch).toEqual(new Uint8Array(32).fill(9));
    expect(state.scope).toEqual({ mode: "scoped", entries: [] });
  });

  it("reads a bunker with a config authority and a proposal, and refuses a nonzero reserved byte", async () => {
    const data = await bunkerBytes();
    data.set(new Uint8Array(32).fill(5), 8 + 360);
    data.set(new Uint8Array(32).fill(6), 8 + 392);
    chain.account = accountOf(data);
    expect((await readBunkerState(identity, base58(OWNER))).scope.mode).toBe("scoped");
    expect((await readOwnerRotation(identity.bunker)).ownerProposal).toEqual(
      new Uint8Array(32).fill(6)
    );

    data[8 + 424] = 1;
    chain.account = accountOf(data);
    await expect(readBunkerState(identity, base58(OWNER))).rejects.toThrow(
      "account data is invalid"
    );
  });

  it("refuses a bunker that another owner owns", async () => {
    chain.account = accountOf(await bunkerBytes());

    await expect(readBunkerState(identity, base58(new Uint8Array(32).fill(8)))).rejects.toThrow(
      "account data is invalid"
    );
  });

  it("refuses a scope whose entry count does not match the length", async () => {
    chain.account = accountOf((await bunkerBytes(1)).subarray(0, 8 + HEADER_LEN + 4 + 64));

    await expect(readBunkerState(identity, base58(OWNER))).rejects.toThrow(
      "account data is invalid"
    );
  });
});
