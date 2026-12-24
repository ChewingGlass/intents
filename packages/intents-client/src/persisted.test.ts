import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { persisted } from "#/persisted";
import { recordedWallets, recordWallet } from "#/vector-confirmed-wallet";

const numbers = {
  parse: (value: unknown): number[] => {
    if (!Array.isArray(value) || value.some((entry) => typeof entry !== "number"))
      throw new Error("expected numbers");

    return value;
  },
};

const items = new Map<string, string>();
const storage = {
  getItem: (key: string) => items.get(key) ?? null,
  setItem: (key: string, value: string) => void items.set(key, value),
  removeItem: (key: string) => void items.delete(key),
};

beforeEach(() => vi.stubGlobal("localStorage", storage));

afterEach(() => {
  vi.unstubAllGlobals();
  items.clear();
});

describe("a persisted value", () => {
  it("reads what it wrote and nothing after a remove", () => {
    const kept = persisted("key", numbers);
    expect(kept.read()).toBeNull();

    kept.write([1, 2]);
    expect(kept.read()).toEqual([1, 2]);

    kept.remove();
    expect(kept.read()).toBeNull();
  });

  it("reads null from text that is not JSON or has another shape", () => {
    items.set("key", "{");
    expect(persisted("key", numbers).read()).toBeNull();

    items.set("key", JSON.stringify(["a"]));
    expect(persisted("key", numbers).read()).toBeNull();
  });

  it("does nothing when the storage refuses", () => {
    const blocked = () => {
      throw new Error("blocked");
    };
    vi.stubGlobal("localStorage", { getItem: blocked, setItem: blocked, removeItem: blocked });

    const kept = persisted("key", numbers);
    kept.write([1]);

    expect(kept.read()).toBeNull();
    expect(() => kept.remove()).not.toThrow();
  });
});

describe("the recorded wallets of an owner", () => {
  it("lists the latest first, once each, up to the limit", () => {
    recordWallet("owner", "a");
    recordWallet("owner", "b");
    recordWallet("owner", "a");
    expect(recordedWallets("owner")).toEqual(["a", "b"]);

    for (let index = 0; index < 60; index++) recordWallet("owner", `w${index}`);
    expect(recordedWallets("owner")).toHaveLength(50);
    expect(recordedWallets("owner")[0]).toBe("w59");
  });

  it("is empty for an owner with none and for a damaged list", () => {
    expect(recordedWallets("owner")).toEqual([]);

    items.set("intents:vector-wallets:owner", "{");
    expect(recordedWallets("owner")).toEqual([]);
  });
});
