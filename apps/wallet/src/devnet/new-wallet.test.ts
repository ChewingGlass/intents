// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { OwnerSigner } from "@/devnet/owner";
import type { VectorWallet } from "@/devnet/vector";

const wallet: VectorWallet = {
  address: "wallet",
  vault: "vault",
  scope: { kind: "own", address: "scope" },
  index: 0,
  origin: "derived",
};

const calls = vi.hoisted(() => ({
  openWallet: vi.fn(),
  findWallets: vi.fn(),
  accountToStart: vi.fn(),
  planIntents: vi.fn(),
  signPlanned: vi.fn(),
  run: vi.fn(),
  transfers: vi.fn(),
  scopeRules: ["org:solana.org", "org:chewing.glass"],
  follows: null as string | null,
}));

vi.mock("@/devnet/session", () => ({
  openWallet: calls.openWallet,
  fundFromWallet: vi.fn(),
  findWallets: calls.findWallets,
  accountToStart: calls.accountToStart,
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: calls.planIntents,
  signPlanned: calls.signPlanned,
  run: calls.run,
}));
vi.mock("@/devnet/scope", async (original) => ({
  ...(await original<typeof import("@/devnet/scope")>()),
  readScope: async () => ({
    follows: calls.follows,
    rules: calls.scopeRules.map((rule) => ({ rule, limits: 0 })),
  }),
}));
vi.mock("@/devnet/rpc", () => ({
  lamports: async () => 0,
  rentExemption: async () => 3_000_000n,
  latestBlockhash: async () => "hash",
  sleep: async () => undefined,
}));
vi.mock("@/devnet/transfer", () => ({
  transfer: (from: string, to: string, amount: bigint) => ({ from, to, amount }),
  sendFromWallet: calls.transfers,
}));
vi.mock("@/devnet/wallet-records", () => ({
  chooseScope: vi.fn(),
  recordWallet: vi.fn(),
  rememberActiveWallet: vi.fn(),
}));

/// The label book, one entry and the fee allowance, at 3,000,000 lamports of rent each.
const FUNDING = 3_000_000n + 5_000_000n;

const openedIntents = () =>
  calls.planIntents.mock.calls[0]?.[0] as {
    interface: string;
    implementation: string;
    inputs: unknown;
  }[];

const owner = {
  address: "owner",
  signOwnTransaction: async () => new Uint8Array(),
} as unknown as OwnerSigner;

beforeEach(() => {
  vi.clearAllMocks();
  calls.openWallet.mockResolvedValue(wallet);
  calls.findWallets.mockResolvedValue([]);
  calls.accountToStart.mockReturnValue(null);
  calls.planIntents.mockResolvedValue({ planned: true });
  calls.signPlanned.mockResolvedValue({ signature: new Uint8Array([1]), envelope: undefined });
  calls.run.mockResolvedValue({ signatures: ["sig"] });
});

describe("a new wallet's scope", () => {
  it("opens the default choice with the create and one signed text that names the bunker", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");

    const session = await openFirstWalletUnder(owner, { kind: "default" });

    expect(session.wallet).toBe(wallet);
    expect(calls.openWallet).toHaveBeenCalledWith(owner, 0, null, undefined, FUNDING);
    expect(openedIntents()).toEqual([
      {
        interface: "chewing.glass/bunker.open@^1",
        implementation: "chewing.glass/intents.bunker.open@^1",
        inputs: { owner: "vault", name: "Bunker 0" },
      },
    ]);
    expect(calls.signPlanned).toHaveBeenCalledOnce();
    expect(calls.run).toHaveBeenCalledOnce();
  });

  it("creates the wallet for custom entries, then signs one text that opens, widens and narrows", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");

    await openFirstWalletUnder(owner, {
      kind: "custom",
      entries: ["org:chewing.glass", "org:ore.com"],
    });

    expect(calls.openWallet).toHaveBeenCalledWith(
      owner,
      0,
      null,
      undefined,
      FUNDING + 2n * 3_000_000n
    );
    expect(calls.planIntents).toHaveBeenCalledOnce();
    const intents = openedIntents();
    expect(intents.map((intent) => intent.interface)).toEqual([
      "chewing.glass/bunker.open@^1",
      "chewing.glass/scope.widen@^1",
      "chewing.glass/scope.narrow@^1",
    ]);
    expect(intents[1]).toMatchObject({
      inputs: { authority: "vault", scope: "scope", entries: ["org:ore.com"], maxRent: "3000000" },
    });
    expect(intents[2]).toMatchObject({ inputs: { remove: ["org:solana.org"] } });
    expect(calls.signPlanned).toHaveBeenCalledOnce();
    expect(calls.run).toHaveBeenCalledOnce();
    expect(calls.transfers).not.toHaveBeenCalled();
  });

  it("refuses custom entries that strand the wallet before it opens", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");

    await expect(
      openFirstWalletUnder(owner, { kind: "custom", entries: ["org:ore.com"] })
    ).rejects.toMatchObject({ failure: { reason: expect.stringContaining("scope.widen") } });
    expect(calls.openWallet).not.toHaveBeenCalled();
  });

  it("skips the plan when a resumed wallet already holds the entries", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");

    await openFirstWalletUnder(
      owner,
      { kind: "custom", entries: calls.scopeRules },
      undefined,
      wallet
    );

    expect(calls.openWallet).not.toHaveBeenCalled();
    expect(calls.planIntents).not.toHaveBeenCalled();
  });

  it("opens an existing scope with the pasted address and passes the refusal on", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");
    // biome-ignore lint/security/noSecrets: a public scope address.
    const address = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    calls.openWallet.mockRejectedValueOnce(new Error("The scope account does not exist."));

    await expect(openFirstWalletUnder(owner, { kind: "existing", address })).rejects.toThrow(
      "The scope account does not exist."
    );
    expect(calls.openWallet).toHaveBeenCalledWith(owner, 0, address, undefined, FUNDING);
  });

  it("opens an existing scope with one text that also follows it", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");
    // biome-ignore lint/security/noSecrets: a public scope address.
    const address = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";

    await openFirstWalletUnder(owner, { kind: "existing", address });

    expect(openedIntents().map((intent) => intent.interface)).toEqual([
      "chewing.glass/bunker.open@^1",
      "chewing.glass/scope.follow@^1",
    ]);
    expect(openedIntents()[1]?.inputs).toEqual({
      authority: "vault",
      scope: "scope",
      follows: address,
    });
  });
});

describe("the first account of an Ed25519 owner", () => {
  it("asks for the scope only when the owner has no account, and opens the default in one action", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");
    const choose = vi.fn().mockResolvedValue({ kind: "default" });

    const session = await openOrFindWallet(owner, undefined, choose);

    expect(choose).toHaveBeenCalledWith(null);
    expect(session.wallet).toBe(wallet);
    expect(session.wallets).toEqual([wallet]);
    expect(calls.openWallet).toHaveBeenCalledOnce();
    expect(calls.signPlanned).toHaveBeenCalledOnce();
  });

  it("opens custom entries with the wallet and one signed text", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");

    await openOrFindWallet(owner, undefined, async () => ({
      kind: "custom",
      entries: ["org:chewing.glass", "org:ore.com"],
    }));

    expect(calls.openWallet).toHaveBeenCalledOnce();
    expect(calls.signPlanned).toHaveBeenCalledOnce();
  });

  it("joins a shared scope that the service checks before it builds the create", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");
    // biome-ignore lint/security/noSecrets: a public scope address.
    const address = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    calls.openWallet.mockResolvedValueOnce(wallet);

    await openOrFindWallet(owner, undefined, async () => ({ kind: "existing", address }));

    expect(calls.openWallet).toHaveBeenCalledWith(owner, 0, address, undefined, FUNDING);
  });

  it("keeps the accounts that discovery found and opens none", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");
    calls.findWallets.mockResolvedValue([wallet]);
    calls.accountToStart.mockReturnValue(wallet);

    const session = await openOrFindWallet(owner, undefined, async () => ({ kind: "default" }));

    expect(session.wallets).toEqual([wallet]);
    expect(calls.openWallet).not.toHaveBeenCalled();
  });

  it("opens an account and lists the ones that the owner must select", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");
    const migrated: VectorWallet = { ...wallet, address: "migrated", origin: "migrated" };
    calls.findWallets.mockResolvedValue([migrated]);

    const session = await openOrFindWallet(owner, undefined, async () => ({ kind: "default" }));

    expect(session.wallet).toBe(wallet);
    expect(session.wallets).toEqual([wallet, migrated]);
  });

  it("applies the choice that a failure left behind, once", async () => {
    const { openOrFindWallet } = await import("@/devnet/new-wallet");
    const entries = ["org:solana.org", "org:chewing.glass", "org:ore.com"];
    calls.planIntents.mockRejectedValueOnce(new Error("The relay refused."));
    await expect(
      openOrFindWallet(owner, undefined, async () => ({ kind: "custom", entries }))
    ).rejects.toThrow("The relay refused.");

    calls.findWallets.mockResolvedValue([wallet]);
    calls.accountToStart.mockReturnValue(wallet);
    calls.planIntents.mockClear();
    await openOrFindWallet(owner, undefined, async () => ({ kind: "default" }));

    expect(openedIntents()).toMatchObject([{ inputs: { entries: ["org:ore.com"] } }]);

    calls.planIntents.mockClear();
    await openOrFindWallet(owner, undefined, async () => ({ kind: "default" }));

    expect(calls.planIntents).not.toHaveBeenCalled();
  });

  it("follows the chosen scope when the bunker landed without the follow", async () => {
    const { openFirstWalletUnder } = await import("@/devnet/new-wallet");
    // biome-ignore lint/security/noSecrets: a public scope address.
    const address = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";

    await openFirstWalletUnder(owner, { kind: "existing", address }, undefined, wallet);

    expect(calls.openWallet).not.toHaveBeenCalled();
    expect(openedIntents()).toMatchObject([{ inputs: { follows: address } }]);
  });
});
