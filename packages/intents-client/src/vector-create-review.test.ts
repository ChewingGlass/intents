import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58, toBase64 } from "#/encoding";
import type { DecodedInstruction } from "#/v1-message";
import {
  type CreateOwner,
  DEVNET_VECTOR_PROGRAMS,
  deriveVectorWallet,
  type FollowedScope,
  KnownGuard,
  reviewVectorCreate,
  SCOPE_GUARD_PROGRAM,
  scopeGuardsOf,
  VectorCreateRefused,
  type VectorCreateRequest,
} from "#/vector-create-review";
import hosted from "./fixtures/hosted-creates.json";
import { account, PAYER, v1Message } from "./test-messages";

const PROGRAMS = DEVNET_VECTOR_PROGRAMS;
const ED25519_KEY = base58(new Uint8Array(32).fill(7));
const ML_DSA_KEY = toBase64(Uint8Array.from({ length: 1312 }, (_, at) => (at * 7 + 3) & 255));
const SHARED_SCOPE = base58(new Uint8Array(32).fill(5));
const SYSTEM = "11111111111111111111111111111111";
const FUNDING = 12_345_678n;

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

/// The addresses that a test derives with the verifier module, without the review. The tail names
/// the own scope.
function derive(owner: Uint8Array, verifierProgram: string, index: number) {
  const tail = new Uint8Array(35);
  new DataView(tail.buffer).setUint16(33, index, true);
  const seed = new Uint8Array(
    createHash("sha256").update(fromBase58(verifierProgram)).update(owner).update(tail).digest()
  );
  const wallet = verifier.programAddress(PROGRAMS.vector, [
    new TextEncoder().encode("vector"),
    seed,
  ]);
  const systemWallet = verifier.programAddress(PROGRAMS.vector, [fromBase58(wallet)]);

  return { wallet, systemWallet, tail };
}

interface Honest {
  request: VectorCreateRequest;
  instructions: DecodedInstruction[][];
  wallet: string;
  systemWallet: string;
}

function honest(
  owner: CreateOwner,
  follows: FollowedScope | null,
  { index = 0, funding = FUNDING as bigint | null } = {}
): Honest {
  const key =
    owner.scheme === "ed25519"
      ? fromBase58(owner.key)
      : Uint8Array.from(Buffer.from(owner.publicKey, "base64"));
  const verifierProgram =
    owner.scheme === "ed25519" ? PROGRAMS.ed25519Verifier : PROGRAMS.mlDsa44Verifier;
  const { wallet, systemWallet, tail } = derive(key, verifierProgram, index);
  const ownScope = verifier.programAddress(PROGRAMS.registry, [
    new TextEncoder().encode("scope"),
    fromBase58(systemWallet),
  ]);
  const defaults = verifier.programAddress(PROGRAMS.registry, [
    new TextEncoder().encode("scope defaults"),
  ]);
  const discriminator = new Uint8Array(
    createHash("sha256").update("global:create_own_scope").digest()
  ).slice(0, 8);
  const vectorAccounts = [
    account(PAYER, true, true),
    account(wallet, false, true),
    account(SYSTEM, false, false),
    account(verifierProgram, false, false),
  ];
  const initialize = {
    program: PROGRAMS.vector,
    accounts: vectorAccounts,
    data: Uint8Array.from([2, ...key, ...tail]),
  };
  const expand = { program: PROGRAMS.vector, accounts: vectorAccounts, data: Uint8Array.from([2]) };
  const amount = new DataView(new ArrayBuffer(8));
  amount.setBigUint64(0, funding ?? 0n, true);
  const transfer = {
    program: SYSTEM,
    accounts: [account(PAYER, true, true), account(systemWallet, false, true)],
    data: Uint8Array.from([2, 0, 0, 0, ...new Uint8Array(amount.buffer)]),
  };
  const createOwnScope = {
    program: PROGRAMS.registry,
    accounts: [
      account(PAYER, true, true),
      account(systemWallet, false, false),
      account(defaults, false, false),
      account(ownScope, false, true),
      account(SYSTEM, false, false),
    ],
    data: discriminator,
  };
  const registrations = (follows?.guards ?? []).map((guard) => ({
    program: guard.program,
    accounts: [
      account(PAYER, true, true),
      account(follows?.address ?? "", false, false),
      account(guard.config, false, false),
      account(systemWallet, false, false),
      account(
        verifier.programAddress(guard.program, [
          new TextEncoder().encode("breaker"),
          fromBase58(follows?.address ?? ""),
          fromBase58(systemWallet),
        ]),
        false,
        true
      ),
      account(SYSTEM, false, false),
    ],
    data: Uint8Array.of(0xd3, 0x7c, 0x43, 0x0f, 0xd3, 0xc2, 0xb2, 0xf0),
  }));
  const first = [
    createOwnScope,
    ...registrations,
    ...(funding === null ? [] : [transfer]),
    initialize,
  ];
  const instructions = owner.scheme === "ed25519" ? [first] : [first, [expand], [expand]];

  return {
    request: {
      programs: PROGRAMS,
      owner,
      follows,
      index,
      payer: PAYER,
      fundLamports: funding,
      messages: instructions.map((list, at) =>
        v1Message(list, { computeUnitLimit: 1_400_000 - at })
      ),
    },
    instructions,
    wallet,
    systemWallet,
  };
}

const withMessage = (honestCreate: Honest, at: number, instructions: DecodedInstruction[]) => ({
  ...honestCreate.request,
  messages: honestCreate.request.messages.map((message, position) =>
    position === at ? v1Message(instructions) : message
  ),
});

const GUARD = KnownGuard.of({
  program: SCOPE_GUARD_PROGRAM,
  config: base58(new Uint8Array(32).fill(3)),
});
const HOSTILE_PROGRAM = base58(new Uint8Array(32).fill(4));

const UNGUARDED: FollowedScope = { address: SHARED_SCOPE, guards: [] };
const GUARDED: FollowedScope = { address: SHARED_SCOPE, guards: [GUARD] };

const ED25519: CreateOwner = { scheme: "ed25519", key: ED25519_KEY };
const ML_DSA_44: CreateOwner = { scheme: "mlDsa44", publicKey: ML_DSA_KEY };

describe("reviewVectorCreate accepts the honest create", () => {
  it.each([
    ["an Ed25519 owner", ED25519, null],
    ["an Ed25519 owner that follows a shared scope", ED25519, UNGUARDED],
    ["an ML-DSA-44 owner", ML_DSA_44, null],
  ])("for %s", async (_name, owner, follows) => {
    const create = honest(owner, follows, { index: 4 });
    const reviewed = await reviewVectorCreate(verifier, create.request);

    expect(reviewed.wallet).toBe(create.wallet);
    expect(reviewed.systemWallet).toBe(create.systemWallet);
  });

  it("for a guarded shared scope, with a registration for each guard", async () => {
    const second = KnownGuard.of({ program: SCOPE_GUARD_PROGRAM, config: SHARED_SCOPE });
    const twoGuards = { ...GUARDED, guards: [GUARD, second] };
    const create = honest(ED25519, twoGuards);

    expect(create.instructions[0]).toHaveLength(5);
    await expect(reviewVectorCreate(verifier, create.request)).resolves.toBeDefined();
  });

  it("without a funding transfer when the page asks for none", async () => {
    const create = honest(ED25519, null, { funding: null });

    await expect(reviewVectorCreate(verifier, create.request)).resolves.toBeDefined();
  });

  it("for the messages that the hosted service compiled", async () => {
    const { ed25519, mlDsa44 } = hosted;
    const reviewedEd25519 = await reviewVectorCreate(verifier, {
      programs: PROGRAMS,
      owner: { scheme: "ed25519", key: ed25519.owner },
      follows: null,
      index: ed25519.index,
      payer: ed25519.payer,
      fundLamports: BigInt(ed25519.fundLamports),
      messages: [ed25519.answer.messageBytes],
    });
    const reviewedMlDsa44 = await reviewVectorCreate(verifier, {
      programs: PROGRAMS,
      owner: { scheme: "mlDsa44", publicKey: mlDsa44.publicKey },
      follows: null,
      index: mlDsa44.index,
      payer: mlDsa44.payer,
      fundLamports: BigInt(mlDsa44.fundLamports),
      messages: mlDsa44.answer.messages,
    });

    expect(reviewedEd25519.wallet).toBe(ed25519.answer.wallet);
    expect(reviewedEd25519.scope).toBe(ed25519.answer.scope);
    expect(reviewedMlDsa44.systemWallet).toBe(mlDsa44.answer.systemWallet);
  });
});

describe("deriveVectorWallet", () => {
  it("derives the addresses that the hosted service created, for both key schemes", async () => {
    const { ed25519, mlDsa44 } = hosted;
    const own = { kind: "own" } as const;

    const edWallet = await deriveVectorWallet(
      verifier,
      PROGRAMS,
      { scheme: "ed25519", key: ed25519.owner },
      own,
      ed25519.index
    );
    const mlWallet = await deriveVectorWallet(
      verifier,
      PROGRAMS,
      { scheme: "mlDsa44", publicKey: mlDsa44.publicKey },
      own,
      mlDsa44.index
    );

    expect([edWallet.wallet, edWallet.systemWallet]).toEqual([
      ed25519.answer.wallet,
      ed25519.answer.systemWallet,
    ]);
    expect([mlWallet.wallet, mlWallet.systemWallet]).toEqual([
      mlDsa44.answer.wallet,
      mlDsa44.answer.systemWallet,
    ]);
  });
});

describe("reviewVectorCreate refuses", () => {
  const refuses = (request: VectorCreateRequest, reason: RegExp) =>
    expect(reviewVectorCreate(verifier, request)).rejects.toThrow(reason);

  it("a changed funding amount", async () => {
    const create = honest(ED25519, null);

    await refuses({ ...create.request, fundLamports: FUNDING + 1n }, /funding transfer/);
  });

  it("a changed funding recipient", async () => {
    const create = honest(ED25519, null);
    const [scope, transfer, initialize] = create.instructions[0] ?? [];
    if (scope === undefined || transfer === undefined || initialize === undefined)
      throw new Error("setup");
    const stolen = {
      ...transfer,
      accounts: [
        account(PAYER, true, true),
        account(PAYER === SHARED_SCOPE ? SYSTEM : SHARED_SCOPE, false, true),
      ],
    };

    await refuses(withMessage(create, 0, [scope, stolen, initialize]), /funding transfer/);
  });

  it("an extra instruction", async () => {
    const create = honest(ED25519, null);
    const drain = {
      program: SYSTEM,
      accounts: [account(PAYER, true, true), account(SHARED_SCOPE, false, true)],
      data: Uint8Array.from([2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
    };

    await refuses(
      withMessage(create, 0, [...(create.instructions[0] ?? []), drain]),
      /holds 4 instructions/
    );
  });

  it("a changed identity", async () => {
    const create = honest(ED25519, null);
    const [scope, transfer, initialize] = create.instructions[0] ?? [];
    if (scope === undefined || transfer === undefined || initialize === undefined)
      throw new Error("setup");
    const tampered = (change: (data: Uint8Array) => void) => {
      const data = initialize.data.slice();
      change(data);

      return withMessage(create, 0, [scope, transfer, { ...initialize, data }]);
    };

    await refuses(
      tampered((data) => data.fill(8, 1, 33)),
      /Vector Initialize/
    );
    await refuses(
      tampered((data) => data.fill(5, 34, 66)),
      /Vector Initialize/
    );
    await refuses(
      tampered((data) => data.fill(1, 66, 67)),
      /Vector Initialize/
    );
    await refuses({ ...create.request, index: 1 }, /create_own_scope/);
    await refuses({ ...create.request, follows: GUARDED }, /holds 3 instructions/);
    await refuses(
      { ...create.request, owner: { scheme: "ed25519", key: base58(new Uint8Array(32).fill(8)) } },
      /create_own_scope/
    );
  });

  it("a wrong program id", async () => {
    const create = honest(ED25519, null);
    const [scope, transfer, initialize] = create.instructions[0] ?? [];
    if (scope === undefined || transfer === undefined || initialize === undefined)
      throw new Error("setup");

    await refuses(
      withMessage(create, 0, [scope, transfer, { ...initialize, program: SHARED_SCOPE }]),
      /Vector Initialize/
    );
    await refuses(
      withMessage(create, 0, [{ ...scope, program: SHARED_SCOPE }, transfer, initialize]),
      /create_own_scope/
    );
    await refuses(
      withMessage(create, 0, [
        scope,
        transfer,
        {
          ...initialize,
          accounts: initialize.accounts.map((a, at) =>
            at === 3 ? { ...a, address: PROGRAMS.mlDsa44Verifier } : a
          ),
        },
      ]),
      /Vector Initialize/
    );
  });

  it("a message with another signer, a priority fee, or a budget above the bounds", async () => {
    const create = honest(ED25519, null);
    const list = create.instructions[0] ?? [];
    const replace = (message: string): VectorCreateRequest => ({
      ...create.request,
      messages: [message],
    });

    await refuses(replace(v1Message(list, { extraSigner: true })), /payer alone/);
    await refuses(replace(v1Message(list, { priorityFee: 1n })), /budget/);
    await refuses(replace(v1Message(list, { computeUnitLimit: 1_400_001 })), /budget/);
  });

  it("a guard registration that the scope does not require, or one that the scope requires and lacks", async () => {
    await refuses(
      { ...honest(ED25519, GUARDED).request, follows: UNGUARDED },
      /holds 4 instructions/
    );
    await refuses(
      { ...honest(ED25519, UNGUARDED).request, follows: GUARDED },
      /holds 3 instructions/
    );
  });

  it("a guard registration with another counter", async () => {
    const create = honest(ED25519, GUARDED);
    const [scope, registration, transfer, initialize] = create.instructions[0] ?? [];
    if (
      scope === undefined ||
      registration === undefined ||
      transfer === undefined ||
      initialize === undefined
    )
      throw new Error("setup");
    const accounts = registration.accounts.map((a, at) =>
      at === 4 ? { ...a, address: PAYER === SYSTEM ? SYSTEM : SHARED_SCOPE } : a
    );

    await refuses(
      withMessage(create, 0, [scope, { ...registration, accounts }, transfer, initialize]),
      /guard registration/
    );
  });

  it("a missing or extra ML-DSA-44 message, and bytes that are no v1 message", async () => {
    const create = honest(ML_DSA_44, null);

    await refuses(
      { ...create.request, messages: create.request.messages.slice(0, 2) },
      /holds 2 messages/
    );
    await refuses(
      {
        ...create.request,
        messages: [...create.request.messages, create.request.messages[1] ?? ""],
      },
      /holds 4 messages/
    );
    await refuses(
      {
        ...create.request,
        messages: [toBase64(new Uint8Array([1, 2, 3])), ...create.request.messages.slice(1)],
      },
      /does not decode/
    );
  });

  it("an error that names the refusal type", async () => {
    const create = honest(ED25519, null);

    await expect(
      reviewVectorCreate(verifier, { ...create.request, fundLamports: 1n })
    ).rejects.toBeInstanceOf(VectorCreateRefused);
  });
});

describe("KnownGuard", () => {
  it("refuses a guard program other than the scope guard, and names it", () => {
    expect(() => KnownGuard.of({ program: HOSTILE_PROGRAM, config: GUARD.config })).toThrow(
      `unknown guard program ${HOSTILE_PROGRAM}`
    );
  });

  it("is the only guard that a review accepts", () => {
    const hostile = { program: HOSTILE_PROGRAM, config: GUARD.config };
    // @ts-expect-error a plain guard target did not pass the check of `KnownGuard.of`.
    const follows: FollowedScope = { address: SHARED_SCOPE, guards: [hostile] };

    expect(follows.guards).toHaveLength(1);
  });
});

describe("scopeGuardsOf", () => {
  const scopeAccount = (guards: number, program = SCOPE_GUARD_PROGRAM) => {
    const data = new Uint8Array(384);
    data.set([212, 27, 141, 63, 221, 164, 102, 214]);
    data[8 + 109] = guards;
    Array.from({ length: Math.min(guards, 4) }, (_, slot) =>
      data.set([...fromBase58(program), ...fromBase58(GUARD.config)], 124 + 64 * slot)
    );

    return data;
  };
  const guardsOf = (data: Uint8Array, owner = PROGRAMS.registry) =>
    scopeGuardsOf({ owner, data }, PROGRAMS.registry);

  it("reads every guard of a scope, and none for a scope without one", () => {
    expect(guardsOf(scopeAccount(1))).toEqual([GUARD]);
    expect(guardsOf(scopeAccount(2))).toEqual([GUARD, GUARD]);
    expect(guardsOf(scopeAccount(0))).toEqual([]);
  });

  it("refuses bytes that are no scope", () => {
    expect(() => guardsOf(new Uint8Array(384))).toThrow(VectorCreateRefused);
    expect(() => guardsOf(new Uint8Array(10))).toThrow(VectorCreateRefused);
    expect(() => guardsOf(scopeAccount(5))).toThrow(VectorCreateRefused);
  });

  it("refuses a scope account that another program owns", () => {
    expect(() => guardsOf(scopeAccount(1), HOSTILE_PROGRAM)).toThrow(/not a registry scope/);
  });

  it("refuses a scope that names a hostile guard program", () => {
    expect(() => guardsOf(scopeAccount(1, HOSTILE_PROGRAM))).toThrow(
      `unknown guard program ${HOSTILE_PROGRAM}`
    );
  });
});
