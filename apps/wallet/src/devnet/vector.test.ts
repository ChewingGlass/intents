// @vitest-environment jsdom
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { base58, fromBase58, fromBase64 } from "@intents/client/encoding";
import migrated from "@intents/client/fixtures/migrated-wallet.json";
import { ServiceError } from "@intents/client/service";
import { DEVNET_VECTOR_PROGRAMS } from "@intents/client/vector-create-review";
import { beforeEach, describe, expect, it, vi } from "vitest";

const posts = vi.hoisted(() => ({ calls: [] as { path: string; body: unknown }[] }));
const service = vi.hoisted(() => ({
  answer: (_path: string, _body: unknown): unknown => ({}),
}));

const review = vi.hoisted(() => ({
  requests: [] as unknown[],
  setups: [] as unknown[],
  result: { wallet: "", systemWallet: "", scope: "" } as Record<string, string>,
  refusal: null as Error | null,
}));

const chain = vi.hoisted(() => ({
  accounts: {} as Record<string, { owner: string; data: Uint8Array }>,
}));

const WASM = "../../packages/intents-verifier/wasm/verifier.wasm";

/// The page's verifier module over the accounts that a test sets. The review of the create
/// transactions has its own tests in `@intents/client`, so here it returns what the test sets and
/// records what the page asked it to review.
vi.mock("@/devnet/verifier", async () => {
  const { confirmedWallets } = await import("@intents/client/vector-confirmed-wallet");
  const { Verifier } = await import("@intents/verifier");
  const verifier = await Verifier.load(readFileSync(WASM));
  const readAccount = async (address: string) => chain.accounts[address] ?? null;

  return {
    confirmedWallets: (
      owner: Parameters<typeof confirmedWallets>[1],
      claims: Parameters<typeof confirmedWallets>[2]
    ) => confirmedWallets({ verifier, readAccount, cluster: "devnet" }, owner, claims),
    reviewVectorCreate: async (request: unknown) => {
      review.requests.push(request);
      if (review.refusal !== null) throw review.refusal;

      return review.result;
    },
    reviewScopeSetup: async (request: unknown) => {
      review.setups.push(request);
      if (review.refusal !== null) throw review.refusal;

      return review.result;
    },
    programAddress: async (program: string, seeds: readonly Uint8Array[]) =>
      verifier.programAddress(program, seeds),
  };
});

vi.mock("@/devnet/scope", () => ({
  readScope: async () => ({ guards: [] }),
}));

vi.mock("@/devnet/rpc", () => ({
  readAccount: async (address: string) => chain.accounts[address] ?? null,
}));

vi.mock("@/devnet/service-http", () => ({
  servicePost: async (path: string, body: unknown, schema: { parse: (v: unknown) => unknown }) => {
    posts.calls.push({ path, body });

    return schema.parse(service.answer(path, body));
  },
}));

const OWNER = base58(new Uint8Array(32).fill(7));
const SHARED = base58(new Uint8Array(32).fill(9));
const ROUTE = { scheme: "ed25519", owner: OWNER } as const;

beforeEach(() => {
  chain.accounts = {};
  posts.calls = [];
  review.requests = [];
  review.setups = [];
  review.refusal = null;
});

/// What the service answers for a create, when it names the wallet that the review derives.
function answerFor(index: number) {
  const own = { wallet: "wallet", systemWallet: "vault", scope: "scope" };
  review.result = own;

  return { ...own, messageBytes: "bQ==", index };
}

describe("creating a wallet", () => {
  it("sends no followed scope for a wallet that follows none", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = answerFor(0);
    service.answer = () => answer;

    const { wallet } = await createWallet(ROUTE, 0, null, OWNER);

    expect(posts.calls).toHaveLength(1);
    expect(posts.calls[0]?.path).toBe("/v1/vector-wallets/create");
    expect(posts.calls[0]?.body).toEqual({
      owner: OWNER,
      scheme: "ed25519",
      payer: OWNER,
      index: 0,
    });
    expect(wallet.scope).toEqual({ kind: "own", address: answer.scope });
  });

  it("sends the shared scope to follow, and keeps the own scope", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = answerFor(0);
    service.answer = () => answer;

    const { wallet } = await createWallet(ROUTE, 0, SHARED, OWNER);

    expect(posts.calls[0]?.body).toMatchObject({ follows: SHARED });
    expect(wallet.scope).toEqual({ kind: "own", address: answer.scope });
    expect(review.requests[0]).toMatchObject({ follows: { address: SHARED, guards: [] } });
  });

  it("shows the refusal of the service for a missing scope", async () => {
    const { createWallet } = await import("@/devnet/vector");
    service.answer = () => {
      throw new ServiceError(404, "scope_missing", "The scope account does not exist.", null);
    };

    await expect(createWallet(ROUTE, 0, SHARED, OWNER)).rejects.toMatchObject({
      failure: { message: "The scope account does not exist." },
    });
  });

  it("refuses an answer that names another scope than the page derives", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = { ...answerFor(0), scope: SHARED };
    service.answer = () => answer;

    await expect(createWallet(ROUTE, 0, null, OWNER)).rejects.toThrow(
      /another wallet than the key derives/
    );
  });

  it("has the page review the create messages with its own values", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = answerFor(2);
    service.answer = () => answer;

    await createWallet(ROUTE, 2, null, SHARED, 12_345n);

    expect(review.requests).toEqual([
      {
        owner: { scheme: "ed25519", key: OWNER },
        follows: null,
        index: 2,
        payer: SHARED,
        fundLamports: 12_345n,
        messages: ["bQ=="],
      },
    ]);
  });

  it("does not return messages that the review refuses", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = answerFor(0);
    service.answer = () => answer;
    review.refusal = new Error("the funding transfer changed");

    await expect(createWallet(ROUTE, 0, null, OWNER, 1n)).rejects.toThrow(
      /funding transfer changed/
    );
  });
});

describe("discovering the wallets of an ML-DSA-44 owner", () => {
  const PUBLIC_KEY = Buffer.from(Uint8Array.from({ length: 1312 }, (_, at) => (at * 7 + 3) & 255));
  const route = {
    scheme: "mlDsa44",
    owner: PUBLIC_KEY.toString("base64"),
    identity: base58(createHash("sha256").update(PUBLIC_KEY).digest()),
  } as const;

  /// The address as the service derives it: the seed hashes the verifier, the whole key and the tail.
  async function serviceAddress(index: number, key: Uint8Array = PUBLIC_KEY) {
    const { programAddress } = await import("@/devnet/verifier");
    const { DEVNET_VECTOR_PROGRAMS } = await import("@intents/client/vector-create-review");
    const tail = new Uint8Array(35);
    new DataView(tail.buffer).setUint16(33, index, true);
    const seed = createHash("sha256")
      .update(fromBase58(DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier))
      .update(key)
      .update(tail)
      .digest();
    const address = await programAddress(DEVNET_VECTOR_PROGRAMS.vector, [
      new TextEncoder().encode("vector"),
      new Uint8Array(seed),
    ]);
    const systemWallet = await programAddress(DEVNET_VECTOR_PROGRAMS.vector, [fromBase58(address)]);

    return { address, systemWallet };
  }

  const card = async (index: number, key: Uint8Array = PUBLIC_KEY) => ({
    ...(await serviceAddress(index, key)),
    index,
    migrated: false,
  });

  it("finds the wallet that the whole key derives", async () => {
    const { discoverWallets } = await import("@/devnet/vector");
    const found = await card(2);
    service.answer = () => ({ wallets: [found] });

    const wallets = await discoverWallets(route, []);

    expect(wallets.map((wallet) => wallet.address)).toEqual([found.address]);
  });

  it("drops a wallet that the hash of the key derives", async () => {
    const { discoverWallets } = await import("@/devnet/vector");
    const hashed = await card(2, createHash("sha256").update(PUBLIC_KEY).digest());
    service.answer = () => ({ wallets: [hashed] });

    expect(await discoverWallets(route, [])).toEqual([]);
  });
});

describe("discovering a wallet that the key does not derive", () => {
  const { address, owner, data } = migrated.account;
  const card = { address, systemWallet: "service", scope: "service", index: 7, migrated: true };

  beforeEach(() => {
    chain.accounts = { [address]: { owner, data: fromBase64(data) } };
    service.answer = () => ({ wallets: [card] });
  });

  it("takes a migrated wallet with the fields that its account stores", async () => {
    const { discoverWallets } = await import("@/devnet/vector");

    const [wallet] = await discoverWallets({ scheme: "ed25519", owner: migrated.ownerKey }, []);

    expect(wallet).toMatchObject({
      address,
      vault: migrated.wallet.systemWallet,
      index: migrated.wallet.index,
      origin: "migrated",
    });
    expect(wallet?.scope.address).not.toBe("service");
  });

  it("drops a wallet of another key that the service calls migrated", async () => {
    const { discoverWallets } = await import("@/devnet/vector");

    expect(await discoverWallets(ROUTE, [])).toEqual([]);
  });
});

describe("choosing the index of a new scope", () => {
  it("skips a scope that an earlier setup left behind", async () => {
    const { programAddress } = await import("@/devnet/verifier");
    const { unusedScopeIndex } = await import("@/devnet/vector");
    const first = await programAddress(DEVNET_VECTOR_PROGRAMS.registry, [
      new TextEncoder().encode("scope"),
      fromBase58(OWNER),
      Uint8Array.of(0, 0),
    ]);
    chain.accounts = { [first]: { owner: "registry", data: new Uint8Array() } };

    expect(await unusedScopeIndex(OWNER)).toBe(1);
  });
});

describe("creating a scope and its first wallet", () => {
  const CHOICE = {
    scopeIndex: 2,
    walletIndex: 1,
    rules: ["org:chewing.glass"],
    guardLamports: "1000000000",
  };
  const answer = {
    wallet: "wallet",
    systemWallet: "vault",
    scope: "scope",
    index: 1,
    messageBytes: ["bQ==", "bg=="],
  };

  it("has the page review the setup messages with its own request", async () => {
    const { createScopedWallet } = await import("@/devnet/vector");
    service.answer = () => answer;
    review.result = { wallet: "wallet", systemWallet: "vault", scope: "scope", ownScope: "own" };

    const { wallet, follows, messages } = await createScopedWallet(OWNER, CHOICE);

    expect(review.setups).toEqual([
      {
        owner: OWNER,
        scopeIndex: 2,
        walletIndex: 1,
        rules: ["org:chewing.glass"],
        guardLamports: 1_000_000_000n,
        messages: ["bQ==", "bg=="],
      },
    ]);
    expect(wallet).toMatchObject({ address: "wallet", vault: "vault", index: 1 });
    expect(wallet.scope).toEqual({ kind: "own", address: "own" });
    expect(follows).toBe("scope");
    expect(messages).toEqual(["bQ==", "bg=="]);
  });

  it("reviews a setup without a guard", async () => {
    const { createScopedWallet } = await import("@/devnet/vector");
    service.answer = () => answer;
    review.result = { wallet: "wallet", systemWallet: "vault", scope: "scope" };

    await createScopedWallet(OWNER, { ...CHOICE, guardLamports: null });

    expect(review.setups[0]).toMatchObject({ guardLamports: null });
  });

  it("does not return messages that the review refuses", async () => {
    const { createScopedWallet } = await import("@/devnet/vector");
    service.answer = () => answer;
    review.refusal = new Error("the guard configuration changed");

    await expect(createScopedWallet(OWNER, CHOICE)).rejects.toThrow(/guard configuration changed/);
  });

  it("refuses an answer that names another wallet than the review derives", async () => {
    const { createScopedWallet } = await import("@/devnet/vector");
    service.answer = () => ({ ...answer, scope: "other" });
    review.result = { wallet: "wallet", systemWallet: "vault", scope: "scope" };

    await expect(createScopedWallet(OWNER, CHOICE)).rejects.toThrow(
      /another wallet than the key derives/
    );
  });

  it("refuses a guard cap that is no lamport amount", async () => {
    const { createScopedWallet } = await import("@/devnet/vector");
    service.answer = () => answer;

    await expect(createScopedWallet(OWNER, { ...CHOICE, guardLamports: "1e9" })).rejects.toThrow(
      /lamport amount/
    );
  });
});
