import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58 } from "#/encoding";
import type { PageAccount } from "#/page-account";
import {
  DEVNET_VECTOR_PROGRAMS,
  guardCounter,
  guardRegistrations,
  KnownGuard,
  ownScopeAddress,
  SCOPE_GUARD_PROGRAM,
} from "#/vector-create-review";
import { followSetup } from "#/vector-follow-setup";

const key = (byte: number) => base58(new Uint8Array(32).fill(byte));
const PAYER = key(1);
const SYSTEM_WALLET = key(2);
const SCOPE = key(3);
const REGISTRY = DEVNET_VECTOR_PROGRAMS.registry;
const CONFIG = key(5);
const GUARD = KnownGuard.of({ program: SCOPE_GUARD_PROGRAM, config: CONFIG });

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

const follow = (follows: string | null) => ({
  intents: [{ interface: "solana.org/scope.follow@^1", inputs: { follows } }],
});

const setup = (plan: object, accounts: Record<string, PageAccount>) =>
  followSetup(verifier, async (address) => accounts[address] ?? null, {
    registry: REGISTRY,
    plan,
    payer: PAYER,
    systemWallet: SYSTEM_WALLET,
  });

function scopeAccount(guardPrograms: string[], owner = REGISTRY): PageAccount {
  const data = new Uint8Array(536);
  data.set([212, 27, 141, 63, 221, 164, 102, 214]);
  data[8 + 109] = guardPrograms.length;
  guardPrograms.forEach((program, slot) => {
    data.set([...fromBase58(program), ...fromBase58(CONFIG)], 124 + 98 * slot);
  });

  return { owner, data };
}

describe("followSetup", () => {
  it("is empty for a plan that follows no scope", async () => {
    expect(await setup({ intents: [{ interface: "solana.org/token.transfer@^1" }] }, {})).toEqual(
      []
    );
    expect(await setup(follow(null), {})).toEqual([]);
  });

  it("registers the wallet with a guard that has no counter yet", async () => {
    const scope = { [SCOPE]: scopeAccount([SCOPE_GUARD_PROGRAM]) };
    const registration = guardRegistrations(
      verifier,
      { address: SCOPE, guards: [GUARD] },
      PAYER,
      SYSTEM_WALLET
    );
    expect(await setup(follow(SCOPE), scope)).toEqual(registration);

    const counter = guardCounter(verifier, SCOPE, GUARD, SYSTEM_WALLET);
    const counterAccount = { owner: SCOPE_GUARD_PROGRAM, data: new Uint8Array(1) };
    expect(await setup(follow(SCOPE), { ...scope, [counter]: counterAccount })).toEqual([]);
  });

  it("refuses a scope that names a guard program other than the scope guard", async () => {
    const hostile = key(6);
    const scope = { [SCOPE]: scopeAccount([SCOPE_GUARD_PROGRAM, hostile]) };

    await expect(setup(follow(SCOPE), scope)).rejects.toThrow(`unknown guard program ${hostile}`);
  });

  it("refuses a scope account that another program owns", async () => {
    const scope = { [SCOPE]: scopeAccount([SCOPE_GUARD_PROGRAM], key(6)) };

    await expect(setup(follow(SCOPE), scope)).rejects.toThrow(/not a registry scope/);
  });

  it("refuses a scope that the page cannot read", async () => {
    await expect(setup(follow(SCOPE), {})).rejects.toThrow(/cannot read the followed scope/);
  });

  it("registers a bound wallet with the scope guard of its own scope when its counter is missing", async () => {
    const own = ownScopeAddress(verifier, REGISTRY, SYSTEM_WALLET);
    const bound = (enforced: boolean) => ({ [own]: governing([SCOPE_GUARD_PROGRAM], enforced) });
    const registration = guardRegistrations(
      verifier,
      { address: own, guards: [GUARD] },
      PAYER,
      SYSTEM_WALLET
    );

    expect(await setup(transfer, bound(true))).toEqual(registration);
    expect(await setup(transfer, bound(false))).toEqual([]);
  });

  it("registers a follower with the scope that it follows, and leaves out an unknown guard", async () => {
    const own = ownScopeAddress(verifier, REGISTRY, SYSTEM_WALLET);
    const other = key(6);
    const accounts = {
      [own]: governing([], true, SCOPE),
      [SCOPE]: scopeAccount([SCOPE_GUARD_PROGRAM, other]),
    };
    const registration = guardRegistrations(
      verifier,
      { address: SCOPE, guards: [GUARD] },
      PAYER,
      SYSTEM_WALLET
    );

    expect(await setup(transfer, accounts)).toEqual(registration);
    expect(await setup(follow(SCOPE), accounts)).toEqual(registration);
  });
});

const transfer = { intents: [{ interface: "solana.org/token.transfer@^1" }] };

/// An own scope with `guardPrograms`, its enforcement, and the scope that it follows.
function governing(guardPrograms: string[], enforced: boolean, follows?: string): PageAccount {
  const account = scopeAccount(guardPrograms);
  account.data[8 + 74] = enforced ? 1 : 0;
  if (follows !== undefined) account.data.set(fromBase58(follows), 8 + 76);

  return account;
}
