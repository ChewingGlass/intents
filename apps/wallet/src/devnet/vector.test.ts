// @vitest-environment jsdom
import { createHash } from "node:crypto";
import { base58, fromBase58 } from "@intents/client/encoding";
import { ServiceError } from "@intents/client/service";
import { beforeEach, describe, expect, it, vi } from "vitest";

const posts = vi.hoisted(() => ({ calls: [] as { path: string; body: unknown }[] }));
const service = vi.hoisted(() => ({
  answer: (_path: string, _body: unknown): unknown => ({}),
}));

const review = vi.hoisted(() => ({
  requests: [] as unknown[],
  setups: [] as unknown[],
  result: { wallet: "", systemWallet: "", scope: "" },
  refusal: null as Error | null,
}));

/// A stand-in for the page's wasm derivation: a hash of the program and the seeds. The review of the
/// create transactions has its own tests in `@intents/client`, so this stand-in returns what the
/// test sets and records what the page asked it to review.
vi.mock("@/devnet/verifier", async () => {
  const { deriveVectorWallet } = await import("@intents/client/vector-create-review");
  const { DEVNET_VECTOR_PROGRAMS } = await import("@intents/client/vector-create-review");
  const standIn = {
    programAddress: (program: string, seeds: readonly Uint8Array[]) =>
      base58(
        createHash("sha256")
          .update(program)
          .update(Buffer.concat(seeds.map((seed) => Buffer.from(seed))))
          .digest()
      ),
  };

  return {
    deriveVectorWallet: (
      owner: Parameters<typeof deriveVectorWallet>[2],
      scope: Parameters<typeof deriveVectorWallet>[3],
      index: number
    ) => deriveVectorWallet(standIn, DEVNET_VECTOR_PROGRAMS, owner, scope, index),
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
      standIn.programAddress(program, seeds),
  };
});

vi.mock("@/devnet/scope", () => ({
  readScope: async () => ({ guard: null }),
}));

vi.mock("@/devnet/service-http", () => ({
  servicePost: async (path: string, body: unknown, schema: { parse: (v: unknown) => unknown }) => {
    posts.calls.push({ path, body });

    return schema.parse(service.answer(path, body));
  },
}));

const OWNER = base58(new Uint8Array(32).fill(7));
const SHARED = base58(new Uint8Array(32).fill(9));
const ED25519_OWNER = { scheme: "ed25519", key: OWNER } as const;
const ROUTE = { scheme: "ed25519", owner: OWNER } as const;

beforeEach(() => {
  posts.calls = [];
  review.requests = [];
  review.setups = [];
  review.refusal = null;
});

/// What the service answers for the wallet that the key derives.
async function answerFor(scope: import("@/devnet/vector").IdentityScope, index: number) {
  const { deriveWallet, scopeOf } = await import("@/devnet/vector");
  const wallet = await deriveWallet({ owner: ED25519_OWNER, scope, index });
  const named = await scopeOf(scope, wallet.vault);
  review.result = { wallet: wallet.address, systemWallet: wallet.vault, scope: named.address };

  return {
    wallet: wallet.address,
    systemWallet: wallet.vault,
    messageBytes: "bQ==",
    index,
    scope: named.address,
    scopeKind: named.kind,
  };
}

describe("the identity of a wallet", () => {
  it("derives other wallets for an own scope, a shared scope and another index", async () => {
    const { deriveWallet } = await import("@/devnet/vector");
    const own = await deriveWallet({ owner: ED25519_OWNER, scope: { kind: "own" }, index: 0 });
    const shared = await deriveWallet({
      owner: ED25519_OWNER,
      scope: { kind: "shared", address: SHARED },
      index: 0,
    });
    const next = await deriveWallet({ owner: ED25519_OWNER, scope: { kind: "own" }, index: 1 });

    expect(new Set([own.address, shared.address, next.address]).size).toBe(3);
  });

  it("puts the own scope at the registry account of the vault", async () => {
    const { deriveWallet, ownScopeAddress, scopeOf } = await import("@/devnet/vector");
    const { vault } = await deriveWallet({
      owner: ED25519_OWNER,
      scope: { kind: "own" },
      index: 0,
    });

    expect(fromBase58(await ownScopeAddress(vault))).toHaveLength(32);
    expect(await scopeOf({ kind: "own" }, vault)).toEqual({
      kind: "own",
      address: await ownScopeAddress(vault),
    });
  });
});

describe("creating a wallet", () => {
  it("sends no scope for an own scope", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = await answerFor({ kind: "own" }, 0);
    service.answer = () => answer;

    const { wallet } = await createWallet(ROUTE, 0, { kind: "own" }, OWNER);

    expect(posts.calls).toHaveLength(1);
    expect(posts.calls[0]?.path).toBe("/v1/vector-wallets/create");
    expect(posts.calls[0]?.body).toEqual({
      owner: OWNER,
      scheme: "ed25519",
      payer: OWNER,
      index: 0,
    });
    expect(wallet.scope.kind).toBe("own");
  });

  it("sends the address of a shared scope", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const shared = { kind: "shared", address: SHARED } as const;
    const answer = await answerFor(shared, 0);
    service.answer = () => answer;

    const { wallet } = await createWallet(ROUTE, 0, shared, OWNER);

    expect(posts.calls[0]?.body).toMatchObject({ scope: SHARED });
    expect(wallet.scope).toEqual({ kind: "shared", address: SHARED });
  });

  it("shows the refusal of the service for a missing scope", async () => {
    const { createWallet } = await import("@/devnet/vector");
    service.answer = () => {
      throw new ServiceError(404, "scope_missing", "The scope account does not exist.", null);
    };

    await expect(
      createWallet(ROUTE, 0, { kind: "shared", address: SHARED }, OWNER)
    ).rejects.toMatchObject({ failure: { message: "The scope account does not exist." } });
  });

  it("refuses an answer that names another scope than the request", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = { ...(await answerFor({ kind: "own" }, 0)), scopeKind: "shared" };
    service.answer = () => answer;

    await expect(createWallet(ROUTE, 0, { kind: "own" }, OWNER)).rejects.toThrow(
      /another wallet than the key derives/
    );
  });

  it("has the page review the create messages with its own values", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = await answerFor({ kind: "own" }, 2);
    service.answer = () => answer;

    await createWallet(ROUTE, 2, { kind: "own" }, SHARED, 12_345n);

    expect(review.requests).toEqual([
      {
        owner: { scheme: "ed25519", key: OWNER },
        scope: { kind: "own" },
        index: 2,
        payer: SHARED,
        fundLamports: 12_345n,
        messages: ["bQ=="],
      },
    ]);
  });

  it("has the page read the guard of a shared scope for the review", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const shared = { kind: "shared", address: SHARED } as const;
    const answer = await answerFor(shared, 0);
    service.answer = () => answer;

    await createWallet(ROUTE, 0, shared, OWNER);

    expect(review.requests[0]).toMatchObject({ scope: { ...shared, guard: null } });
  });

  it("does not return messages that the review refuses", async () => {
    const { createWallet } = await import("@/devnet/vector");
    const answer = await answerFor({ kind: "own" }, 0);
    service.answer = () => answer;
    review.refusal = new Error("the funding transfer changed");

    await expect(createWallet(ROUTE, 0, { kind: "own" }, OWNER, 1n)).rejects.toThrow(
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

  const card = async (index: number, key: Uint8Array = PUBLIC_KEY) => {
    const wallet = await serviceAddress(index, key);
    const { ownScopeAddress } = await import("@/devnet/vector");

    return {
      address: wallet.address,
      systemWallet: wallet.systemWallet,
      scope: await ownScopeAddress(wallet.systemWallet),
      scopeKind: "own",
      index,
      migrated: false,
    };
  };

  it("finds the wallet that the whole key derives", async () => {
    const { discoverWallets } = await import("@/devnet/vector");
    const found = await card(2);
    service.answer = () => ({ wallets: [found] });

    const wallets = await discoverWallets(route, [], []);

    expect(wallets.map((wallet) => wallet.address)).toEqual([found.address]);
  });

  it("drops a wallet that the hash of the key derives", async () => {
    const { discoverWallets } = await import("@/devnet/vector");
    const hashed = await card(2, createHash("sha256").update(PUBLIC_KEY).digest());
    service.answer = () => ({ wallets: [hashed] });

    expect(await discoverWallets(route, [], [])).toEqual([]);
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
    review.result = { wallet: "wallet", systemWallet: "vault", scope: "scope" };

    const { wallet, messages } = await createScopedWallet(OWNER, CHOICE);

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
    expect(wallet.scope).toEqual({ kind: "shared", address: "scope" });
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
