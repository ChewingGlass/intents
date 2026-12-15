import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58, toBase64 } from "#/encoding";
import type { DecodedInstruction } from "#/v1-message";
import {
  type CreateOwner,
  type CreateScope,
  DEVNET_VECTOR_PROGRAMS,
  reviewVectorCreate,
  scopeGuardOf,
  VectorCreateRefused,
  type VectorCreateRequest,
} from "#/vector-create-review";
import hosted from "./fixtures/hosted-creates.json";

const PROGRAMS = DEVNET_VECTOR_PROGRAMS;
const PAYER = base58(new Uint8Array(32).fill(9));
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

type Account = { address: string; signer: boolean; writable: boolean };

/// A v1 message of `instructions` that `payer` signs, as the service compiles it.
function v1Message(
  instructions: readonly DecodedInstruction[],
  { computeUnitLimit = 1_400_000, priorityFee = 0n, extraSigner = false } = {}
): string {
  const roles = new Map<string, Account>([
    [PAYER, { address: PAYER, signer: true, writable: true }],
  ]);
  const programs = instructions.map((instruction) => ({
    address: instruction.program,
    signer: false,
    writable: false,
  }));
  for (const account of [...instructions.flatMap((i) => i.accounts), ...programs]) {
    const known = roles.get(account.address);
    roles.set(account.address, {
      address: account.address,
      signer: (known?.signer ?? false) || account.signer,
      writable: (known?.writable ?? false) || account.writable,
    });
  }

  if (extraSigner)
    roles.set(SHARED_SCOPE, { address: SHARED_SCOPE, signer: true, writable: false });
  const rank = (a: Account) => (a.signer ? 0 : 2) + (a.writable ? 0 : 1);
  const accounts = [...roles.values()].sort((a, b) =>
    a.address === PAYER ? -1 : b.address === PAYER ? 1 : rank(a) - rank(b)
  );
  const signers = accounts.filter((a) => a.signer);
  const index = (address: string) => accounts.findIndex((a) => a.address === address);
  const u32 = (value: number) => [
    value & 255,
    (value >> 8) & 255,
    (value >> 16) & 255,
    value >>> 24,
  ];
  const u64 = (value: bigint) =>
    Array.from({ length: 8 }, (_, at) => Number((value >> BigInt(8 * at)) & 255n));
  const bytes = [
    0x81,
    signers.length,
    signers.filter((a) => !a.writable).length,
    accounts.filter((a) => !a.signer && !a.writable).length,
    ...u32(0b11111),
    ...new Array(32).fill(1),
    instructions.length,
    accounts.length,
    ...accounts.flatMap((a) => [...fromBase58(a.address)]),
    ...u64(priorityFee),
    ...u32(computeUnitLimit),
    ...u32(64 * 1024 * 1024),
    ...u32(256 * 1024),
    ...instructions.flatMap((i) => [
      index(i.program),
      i.accounts.length,
      i.data.length & 255,
      i.data.length >> 8,
    ]),
    ...instructions.flatMap((i) => [...i.accounts.map((a) => index(a.address)), ...i.data]),
  ];

  return toBase64(Uint8Array.from(bytes));
}

const account = (address: string, signer: boolean, writable: boolean): Account => ({
  address,
  signer,
  writable,
});

/// The addresses that a test derives with the verifier module, without the review.
function derive(owner: Uint8Array, verifierProgram: string, scope: CreateScope, index: number) {
  const tail = new Uint8Array(35);
  tail[0] = scope.kind === "own" ? 0 : 1;
  if (scope.kind === "shared") tail.set(fromBase58(scope.address), 1);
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
  scope: CreateScope,
  { index = 0, funding = FUNDING as bigint | null } = {}
): Honest {
  const key =
    owner.scheme === "ed25519"
      ? fromBase58(owner.key)
      : Uint8Array.from(Buffer.from(owner.publicKey, "base64"));
  const verifierProgram =
    owner.scheme === "ed25519" ? PROGRAMS.ed25519Verifier : PROGRAMS.mlDsa44Verifier;
  const { wallet, systemWallet, tail } = derive(key, verifierProgram, scope, index);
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
  const guardTarget = scope.kind === "shared" ? scope.guard : null;
  const registration =
    scope.kind === "shared" && guardTarget !== null
      ? [
          {
            program: guardTarget.program,
            accounts: [
              account(PAYER, true, true),
              account(scope.address, false, false),
              account(guardTarget.config, false, false),
              account(systemWallet, false, false),
              account(
                verifier.programAddress(guardTarget.program, [
                  new TextEncoder().encode("breaker"),
                  fromBase58(scope.address),
                  fromBase58(systemWallet),
                ]),
                false,
                true
              ),
              account(SYSTEM, false, false),
            ],
            data: new TextEncoder().encode("ScopeReg"),
          },
        ]
      : [];
  const first = [
    ...(scope.kind === "own" ? [createOwnScope] : registration),
    ...(funding === null ? [] : [transfer]),
    initialize,
  ];
  const instructions = owner.scheme === "ed25519" ? [first] : [first, [expand], [expand]];

  return {
    request: {
      programs: PROGRAMS,
      owner,
      scope,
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

const GUARD = {
  program: base58(new Uint8Array(32).fill(4)),
  config: base58(new Uint8Array(32).fill(3)),
};

const ED25519: CreateOwner = { scheme: "ed25519", key: ED25519_KEY };
const ML_DSA_44: CreateOwner = { scheme: "mlDsa44", publicKey: ML_DSA_KEY };

describe("reviewVectorCreate accepts the honest create", () => {
  it.each([
    ["an Ed25519 owner with an own scope", ED25519, { kind: "own" } as CreateScope],
    [
      "an Ed25519 owner with a shared scope",
      ED25519,
      { kind: "shared", address: SHARED_SCOPE, guard: null } as CreateScope,
    ],
    ["an ML-DSA-44 owner", ML_DSA_44, { kind: "own" } as CreateScope],
  ])("for %s", async (_name, owner, scope) => {
    const create = honest(owner, scope, { index: 4 });
    const reviewed = await reviewVectorCreate(verifier, create.request);

    expect(reviewed.wallet).toBe(create.wallet);
    expect(reviewed.systemWallet).toBe(create.systemWallet);
  });

  it("for a guarded shared scope, with the guard registration", async () => {
    const scope: CreateScope = { kind: "shared", address: SHARED_SCOPE, guard: GUARD };
    const create = honest(ED25519, scope);

    expect(create.instructions[0]).toHaveLength(3);
    await expect(reviewVectorCreate(verifier, create.request)).resolves.toBeDefined();
  });

  it("without a funding transfer when the page asks for none", async () => {
    const create = honest(ED25519, { kind: "own" }, { funding: null });

    await expect(reviewVectorCreate(verifier, create.request)).resolves.toBeDefined();
  });

  it("for the messages that the hosted service compiled", async () => {
    const { ed25519, mlDsa44 } = hosted;
    const reviewedEd25519 = await reviewVectorCreate(verifier, {
      programs: PROGRAMS,
      owner: { scheme: "ed25519", key: ed25519.owner },
      scope: { kind: "own" },
      index: ed25519.index,
      payer: ed25519.payer,
      fundLamports: BigInt(ed25519.fundLamports),
      messages: [ed25519.answer.messageBytes],
    });
    const reviewedMlDsa44 = await reviewVectorCreate(verifier, {
      programs: PROGRAMS,
      owner: { scheme: "mlDsa44", publicKey: mlDsa44.publicKey },
      scope: { kind: "own" },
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

describe("reviewVectorCreate refuses", () => {
  const refuses = (request: VectorCreateRequest, reason: RegExp) =>
    expect(reviewVectorCreate(verifier, request)).rejects.toThrow(reason);

  it("a changed funding amount", async () => {
    const create = honest(ED25519, { kind: "own" });

    await refuses({ ...create.request, fundLamports: FUNDING + 1n }, /funding transfer/);
  });

  it("a changed funding recipient", async () => {
    const create = honest(ED25519, { kind: "own" });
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
    const create = honest(ED25519, { kind: "own" });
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
    const create = honest(ED25519, { kind: "own" });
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
    await refuses(
      { ...create.request, scope: { kind: "shared", address: SHARED_SCOPE, guard: null } },
      /holds 3 instructions/
    );
    await refuses(
      { ...create.request, owner: { scheme: "ed25519", key: base58(new Uint8Array(32).fill(8)) } },
      /create_own_scope/
    );
  });

  it("a wrong program id", async () => {
    const create = honest(ED25519, { kind: "own" });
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
    const create = honest(ED25519, { kind: "own" });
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
    const guarded = honest(ED25519, { kind: "shared", address: SHARED_SCOPE, guard: GUARD });
    const unguarded = { kind: "shared", address: SHARED_SCOPE, guard: null } as const;

    await refuses({ ...guarded.request, scope: unguarded }, /holds 3 instructions/);
    await refuses(
      { ...honest(ED25519, unguarded).request, scope: { ...unguarded, guard: GUARD } },
      /holds 2 instructions/
    );
  });

  it("a guard registration with another counter", async () => {
    const create = honest(ED25519, { kind: "shared", address: SHARED_SCOPE, guard: GUARD });
    const [registration, transfer, initialize] = create.instructions[0] ?? [];
    if (registration === undefined || transfer === undefined || initialize === undefined)
      throw new Error("setup");
    const accounts = registration.accounts.map((a, at) =>
      at === 4 ? { ...a, address: PAYER === SYSTEM ? SYSTEM : SHARED_SCOPE } : a
    );

    await refuses(
      withMessage(create, 0, [{ ...registration, accounts }, transfer, initialize]),
      /guard registration/
    );
  });

  it("a missing or extra ML-DSA-44 message, and bytes that are no v1 message", async () => {
    const create = honest(ML_DSA_44, { kind: "own" });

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
    const create = honest(ED25519, { kind: "own" });

    await expect(
      reviewVectorCreate(verifier, { ...create.request, fundLamports: 1n })
    ).rejects.toBeInstanceOf(VectorCreateRefused);
  });
});

describe("scopeGuardOf", () => {
  const scopeAccount = (program: number, config: number) => {
    const data = new Uint8Array(148);
    data.set([212, 27, 141, 63, 221, 164, 102, 214]);
    data.fill(program, 82, 114);
    data.fill(config, 114, 146);

    return data;
  };

  it("reads the guard of a scope, and none for a scope without one", () => {
    expect(scopeGuardOf(scopeAccount(4, 3))).toEqual(GUARD);
    expect(scopeGuardOf(scopeAccount(0, 0))).toBeNull();
  });

  it("refuses a guard without a config and bytes that are no scope", () => {
    expect(() => scopeGuardOf(scopeAccount(4, 0))).toThrow(VectorCreateRefused);
    expect(() => scopeGuardOf(new Uint8Array(148))).toThrow(VectorCreateRefused);
    expect(() => scopeGuardOf(new Uint8Array(10))).toThrow(VectorCreateRefused);
  });
});
