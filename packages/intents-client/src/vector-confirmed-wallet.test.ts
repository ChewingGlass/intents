import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { base58, fromBase64 } from "#/encoding";
import type { PageAccount } from "#/page-account";
import {
  ConfirmedWallet,
  discoverConfirmedWallets,
  startsAutomatically,
  type WalletChain,
} from "#/vector-confirmed-wallet";
import {
  DEVNET_VECTOR_PROGRAMS,
  deriveVectorWallet,
  ownScopeAddress,
  type ScopeName,
} from "#/vector-create-review";

/// A Vector account that the Rust tests build. It stores another key than the one that derived its
/// address, as an account does after a `Migrate`.
const FIXTURE: {
  ownerKey: string;
  wallet: { systemWallet: string; verifier: string; index: number };
  account: { address: string; owner: string; data: string };
} = JSON.parse(readFileSync(new URL("./fixtures/migrated-wallet.json", import.meta.url), "utf8"));
const { address } = FIXTURE.account;
const STORED: PageAccount = {
  owner: FIXTURE.account.owner,
  data: fromBase64(FIXTURE.account.data),
};
const OWNER = { scheme: "ed25519", key: FIXTURE.ownerKey } as const;
const OTHER = { scheme: "ed25519", key: base58(new Uint8Array(32).fill(7)) } as const;
const VERIFIER_OFFSET = 64;

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

const chainWith = (account: PageAccount | null): WalletChain => ({
  verifier,
  readAccount: async (asked) => (asked === address ? account : null),
  cluster: "devnet",
});

const derived = (scope: ScopeName, index: number) =>
  deriveVectorWallet(verifier, DEVNET_VECTOR_PROGRAMS, OWNER, scope, index);

describe("the wallet of an owner's key", () => {
  it("has another address for an own scope, a shared scope and another index", async () => {
    const addresses = await Promise.all([
      derived({ kind: "own" }, 0),
      derived({ kind: "shared", address: OTHER.key }, 0),
      derived({ kind: "own" }, 1),
    ]);

    expect(new Set(addresses.map(({ wallet }) => wallet)).size).toBe(3);
  });

  it("is confirmed as derived without a read of its account", async () => {
    const { wallet, systemWallet } = await derived({ kind: "own" }, 2);

    expect(
      await ConfirmedWallet.of(chainWith(null), OWNER, { address: wallet, index: 2 })
    ).toMatchObject({
      address: wallet,
      systemWallet,
      scope: ownScopeAddress(verifier, DEVNET_VECTOR_PROGRAMS.registry, systemWallet),
      index: 2,
      origin: "derived",
    });
  });

  it("is confirmed as migrated when its account stores the key", async () => {
    const claim = { address, index: 9 };

    expect(await ConfirmedWallet.of(chainWith(STORED), OWNER, claim)).toMatchObject({
      address,
      systemWallet: FIXTURE.wallet.systemWallet,
      index: FIXTURE.wallet.index,
      origin: "migrated",
    });
  });
});

describe("a wallet that starts without a choice", () => {
  it("is derived, or migrated and recorded by this browser", () => {
    expect(startsAutomatically({ address, origin: "derived" }, [])).toBe(true);
    expect(startsAutomatically({ address, origin: "migrated" }, [address])).toBe(true);
    expect(startsAutomatically({ address, origin: "migrated" }, ["another"])).toBe(false);
  });
});

describe("a wallet that the owner's key does not control", () => {
  const claim = { address, index: 0 };

  it("is refused when its account stores another key", async () => {
    expect(await ConfirmedWallet.of(chainWith(STORED), OTHER, claim)).toBeNull();
  });

  it("is refused when its account does not exist", async () => {
    expect(await ConfirmedWallet.of(chainWith(null), OWNER, claim)).toBeNull();
  });

  it("is refused when Vector does not own its account", async () => {
    const foreign = { ...STORED, owner: DEVNET_VECTOR_PROGRAMS.registry };

    expect(await ConfirmedWallet.of(chainWith(foreign), OWNER, claim)).toBeNull();
  });

  it("is refused when another verifier checks its signatures", async () => {
    const data = STORED.data.map((byte, at) => (at === VERIFIER_OFFSET ? 0 : byte));

    expect(await ConfirmedWallet.of(chainWith({ ...STORED, data }), OWNER, claim)).toBeNull();
  });

  it("is dropped from discovery when the service calls it migrated", async () => {
    const { wallet } = await derived({ kind: "own" }, 0);
    const card = { systemWallet: "service", scope: "service", index: 0 };
    const cards = [
      { ...card, address, migrated: true },
      { ...card, address: wallet, migrated: false },
    ];
    vi.stubGlobal("fetch", async () => Response.json({ wallets: cards }));
    const chain = chainWith(null);
    const discover = (owner: string) => discoverConfirmedWallets("/api", chain, owner, []);

    expect((await discover(OWNER.key)).map((found) => found.address)).toEqual([wallet]);
    vi.unstubAllGlobals();
  });
});
