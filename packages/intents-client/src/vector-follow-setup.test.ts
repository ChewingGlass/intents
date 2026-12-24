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
  intents: [{ interface: "chewing.glass/scope.follow@^1", inputs: { follows } }],
});

const setup = (plan: object, accounts: Record<string, PageAccount>) =>
  followSetup(verifier, async (address) => accounts[address] ?? null, {
    registry: REGISTRY,
    plan,
    payer: PAYER,
    systemWallet: SYSTEM_WALLET,
  });

function scopeAccount(guardPrograms: string[], owner = REGISTRY): PageAccount {
  const data = new Uint8Array(392);
  data.set([212, 27, 141, 63, 221, 164, 102, 214]);
  data[8 + 109] = guardPrograms.length;
  guardPrograms.forEach((program, slot) => {
    data.set([...fromBase58(program), ...fromBase58(CONFIG)], 124 + 64 * slot);
  });

  return { owner, data };
}

describe("followSetup", () => {
  it("is empty for a plan that follows no scope", async () => {
    expect(
      await setup({ intents: [{ interface: "chewing.glass/token.transfer@^1" }] }, {})
    ).toEqual([]);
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
});
