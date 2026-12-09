import { beforeEach, describe, expect, it } from "vitest";

import { forgetCreateKey, keptCreateKey } from "@/devnet/create-key";
import { type FakeIndexedDb, installFakeIndexedDb } from "@/test/indexed-db";

let storage: FakeIndexedDb;

beforeEach(() => {
  storage = installFakeIndexedDb();
});

describe("keptCreateKey", () => {
  it("returns the same key on a reload until the open lands", async () => {
    const first = await keptCreateKey("owner");
    const reloaded = await keptCreateKey("owner");

    expect(reloaded.address).toBe(first.address);
    expect((await reloaded.sign(Uint8Array.of(1))).length).toBe(64);
  });

  it("keeps one key for each owner", async () => {
    expect((await keptCreateKey("owner")).address).not.toBe((await keptCreateKey("other")).address);
  });

  it("makes a new key after the stored one is deleted", async () => {
    const first = await keptCreateKey("owner");
    await forgetCreateKey("owner");

    expect(storage.records.size).toBe(0);
    expect((await keptCreateKey("owner")).address).not.toBe(first.address);
  });

  it("falls back to a key that a reload loses when storage is blocked", async () => {
    storage.failOpening = true;

    const first = await keptCreateKey("owner");

    expect((await keptCreateKey("owner")).address).not.toBe(first.address);
    expect(storage.records.size).toBe(0);
  });
});
