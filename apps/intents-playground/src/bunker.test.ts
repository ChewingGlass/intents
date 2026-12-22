import type { Connected } from "@intents/client/browser-wallet";
import { base58, fromBase64 } from "@intents/client/encoding";
import fixture from "@intents/client/fixtures/migrated-wallet.json";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { bunkerOf } from "@/bunker";

const service = vi.hoisted(() => ({ discover: vi.fn(), create: vi.fn() }));

vi.mock("@intents/client/browser-wallet", () => ({ DEVNET_CHAIN: "solana:devnet" }));
vi.mock("@intents/client/vector-routes", () => ({
  discoverVectorWallets: service.discover,
  createVectorWallet: service.create,
}));
vi.mock("@/verifier", async () => {
  const { Verifier } = await import("@intents/verifier");
  const module = await import("@intents/verifier/verifier.wasm?url&inline");

  return { verifier: () => Verifier.load(module.default) };
});
vi.mock("@/rpc", () => ({
  SIGNING_RPC: "",
  readAccount: async (asked: string) =>
    asked === fixture.account.address
      ? { owner: fixture.account.owner, data: fromBase64(fixture.account.data) }
      : null,
}));

const { address } = fixture.account;
const connected = (key: string): Connected => ({
  wallet: { name: "test", icon: "", accounts: [], features: {} },
  account: { address: key, publicKey: new Uint8Array(32) },
});

beforeEach(() => {
  const card = { address, systemWallet: "service", scope: "service", index: 0, migrated: true };
  service.discover.mockResolvedValue({ wallets: [card] });
  service.create.mockRejectedValue(new Error("a create started"));
});

describe("bunkerOf", () => {
  it("does not take a wallet of another key that the service calls migrated", async () => {
    const other = connected(base58(new Uint8Array(32).fill(7)));

    await expect(bunkerOf(other)).rejects.toThrow("a create started");
  });

  it("takes the system wallet of a migrated wallet from its account", async () => {
    expect(await bunkerOf(connected(fixture.ownerKey))).toMatchObject({
      address,
      systemWallet: fixture.wallet.systemWallet,
    });
  });
});
