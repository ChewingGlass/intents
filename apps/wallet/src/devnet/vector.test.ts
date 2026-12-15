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
  result: { wallet: "", systemWallet: "", scope: "" },
  refusal: null as Error | null,
}));

/// A stand-in for the page's wasm derivation: a hash of the program and the seeds. The review of the
/// create transactions has its own tests in `@intents/client`, so this stand-in returns what the
/// test sets and records what the page asked it to review.
vi.mock("@/devnet/verifier", () => ({
  reviewVectorCreate: async (request: unknown) => {
    review.requests.push(request);
    if (review.refusal !== null) throw review.refusal;

    return review.result;
  },
  programAddress: async (program: string, seeds: readonly Uint8Array[]) =>
    base58(
      createHash("sha256")
        .update(program)
        .update(Buffer.concat(seeds.map((seed) => Buffer.from(seed))))
        .digest()
    ),
}));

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
const ROUTE = { scheme: "ed25519", owner: OWNER } as const;

beforeEach(() => {
  posts.calls = [];
  review.requests = [];
  review.refusal = null;
});

/// What the service answers for the wallet that the key derives.
async function answerFor(scope: import("@/devnet/vector").IdentityScope, index: number) {
  const { deriveWallet, scopeOf } = await import("@/devnet/vector");
  const wallet = await deriveWallet({ key: OWNER, scope, index });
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
    const own = await deriveWallet({ key: OWNER, scope: { kind: "own" }, index: 0 });
    const shared = await deriveWallet({
      key: OWNER,
      scope: { kind: "shared", address: SHARED },
      index: 0,
    });
    const next = await deriveWallet({ key: OWNER, scope: { kind: "own" }, index: 1 });

    expect(new Set([own.address, shared.address, next.address]).size).toBe(3);
  });

  it("puts the own scope at the registry account of the vault", async () => {
    const { deriveWallet, ownScopeAddress, scopeOf } = await import("@/devnet/vector");
    const { vault } = await deriveWallet({ key: OWNER, scope: { kind: "own" }, index: 0 });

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
