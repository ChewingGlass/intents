import { newMnemonic } from "@intents/owner-keys/mnemonic";
import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  enrollOwnerKey,
  forgetOwnerKey,
  promoteNextKey,
  walletNameOf,
} from "@/onboarding/owner-key";
import { installFakeIndexedDb } from "@/test/indexed-db";

const vault = vi.hoisted(() => ({ enrolled: new Set<string>() }));

vi.mock("@/devnet/passkey-vault/vault", () => ({
  enroll: async (name: string) => {
    if (vault.enrolled.has(name)) return { kind: "already-enrolled" };

    vault.enrolled.add(name);
    return { kind: "enrolled", sync: "synced" };
  },
  erase: () => undefined,
  forgetVault: async (name: string) => vault.enrolled.delete(name),
  vaultState: async (name: string) => ({ kind: vault.enrolled.has(name) ? "enrolled" : "missing" }),
}));
vi.mock("@/devnet/owner-text-wallet", () => ({ registerOwnerTextWallet: () => () => undefined }));

beforeEach(() => {
  installFakeIndexedDb();
  vault.enrolled.clear();
});

describe("key slots", () => {
  it("enrolls the next key beside the current one, and refuses a second key in a slot", async () => {
    expect((await enrollOwnerKey(newMnemonic())).kind).toBe("enrolled");
    expect((await enrollOwnerKey(newMnemonic(), "next")).kind).toBe("enrolled");
    expect([...vault.enrolled].sort()).toEqual(["owner-ml-dsa-44", "owner-ml-dsa-44-next"]);

    expect((await enrollOwnerKey(newMnemonic(), "next")).kind).toBe("already-enrolled");
  });

  it("makes the next key current and removes the old key", async () => {
    await enrollOwnerKey(newMnemonic());
    await enrollOwnerKey(newMnemonic(), "next");
    const next = await walletNameOf("next");

    await promoteNextKey();

    expect(await walletNameOf("current")).toBe(next);
    expect([...vault.enrolled]).toEqual(["owner-ml-dsa-44-next"]);
    expect((await enrollOwnerKey(newMnemonic(), "next")).kind).toBe("enrolled");
    expect([...vault.enrolled].sort()).toEqual(["owner-ml-dsa-44", "owner-ml-dsa-44-next"]);
  });

  it("forgets only the slot that it names", async () => {
    await enrollOwnerKey(newMnemonic());
    await enrollOwnerKey(newMnemonic(), "next");

    await forgetOwnerKey("next");

    expect([...vault.enrolled]).toEqual(["owner-ml-dsa-44"]);
  });
});
