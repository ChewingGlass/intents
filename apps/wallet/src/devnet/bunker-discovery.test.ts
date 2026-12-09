import { base58 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { describe, expect, it } from "vitest";

import { type AccountReader, discoverBunkers, type OwnerKeyRef } from "@/devnet/bunker-discovery";
import { KEY_ACCOUNT_FIXED_LENGTH } from "@/devnet/owner-key-layout";

const FIXED = KEY_ACCOUNT_FIXED_LENGTH[OWNER_ML_DSA_44] ?? 0;
const filled = (length: number, byte: number) => new Uint8Array(length).fill(byte);
const address = (byte: number) => base58(filled(32, byte));

const key: OwnerKeyRef = { kind: OWNER_ML_DSA_44, owner: address(7) };
const keyAccountAddress = async () => "KeyAccount";

function keyAccountOf(...bunkers: number[]): Uint8Array {
  return Uint8Array.from([
    ...filled(FIXED, 0),
    ...bunkers.flatMap((byte) => [...filled(32, byte)]),
  ]);
}

function bunkerOf(ownerByte: number, kind = OWNER_ML_DSA_44): Uint8Array {
  const data = filled(64, 0);
  data.set(filled(32, ownerByte), 8);
  data[41] = kind;

  return data;
}

const readerOf = (accounts: Record<string, Uint8Array>): AccountReader => ({
  readKeyAccount: async (requested) => accounts[requested] ?? null,
  readBunker: async (requested) => accounts[requested] ?? null,
});

describe("discoverBunkers", () => {
  it("returns the listed bunkers whose owner is the key, in list order", async () => {
    const reader = readerOf({
      KeyAccount: keyAccountOf(1, 2, 3),
      [address(1)]: bunkerOf(7),
      [address(2)]: bunkerOf(9),
      [address(3)]: bunkerOf(7),
    });

    expect(await discoverBunkers(reader, keyAccountAddress, key)).toEqual([address(1), address(3)]);
  });

  it("drops a listed bunker that is missing or that another kind of key owns", async () => {
    const reader = readerOf({
      KeyAccount: keyAccountOf(1, 2, 3),
      [address(1)]: bunkerOf(7, 0),
      [address(3)]: bunkerOf(7),
    });

    expect(await discoverBunkers(reader, keyAccountAddress, key)).toEqual([address(3)]);
  });

  it("drops a listed bunker whose bytes end before the owner fields", async () => {
    const reader = readerOf({ KeyAccount: keyAccountOf(1), [address(1)]: filled(20, 0) });

    expect(await discoverBunkers(reader, keyAccountAddress, key)).toEqual([]);
  });

  it("reads a repeated entry once", async () => {
    const reads: string[] = [];
    const accounts = { KeyAccount: keyAccountOf(1, 1), [address(1)]: bunkerOf(7) };
    const reader: AccountReader = {
      readKeyAccount: async (requested) => accounts[requested] ?? null,
      readBunker: async (requested) => {
        reads.push(requested);
        return accounts[requested] ?? null;
      },
    };

    expect(await discoverBunkers(reader, keyAccountAddress, key)).toEqual([address(1)]);
    expect(reads).toEqual([address(1)]);
  });

  it("returns none for a key with no key account, or with an empty list", async () => {
    expect(await discoverBunkers(readerOf({}), keyAccountAddress, key)).toEqual([]);
    expect(
      await discoverBunkers(readerOf({ KeyAccount: keyAccountOf() }), keyAccountAddress, key)
    ).toEqual([]);
  });

  it("refuses a list that does not end on an address", async () => {
    const data = Uint8Array.from([...keyAccountOf(1), 0]);

    await expect(
      discoverBunkers(readerOf({ KeyAccount: data }), keyAccountAddress, key)
    ).rejects.toThrow("bunker list is invalid");
  });

  it("refuses a key account shorter than its fixed part", async () => {
    await expect(
      discoverBunkers(readerOf({ KeyAccount: filled(FIXED - 32, 0) }), keyAccountAddress, key)
    ).rejects.toThrow("bunker list is invalid");
  });

  it("reads the list of an Ed25519 key account after its 8-byte header", async () => {
    const data = Uint8Array.from([...filled(8, 0), ...filled(32, 1)]);
    const reader = readerOf({ KeyAccount: data, [address(1)]: bunkerOf(7, 0) });

    expect(await discoverBunkers(reader, keyAccountAddress, { ...key, kind: 0 })).toEqual([
      address(1),
    ]);
  });
});
