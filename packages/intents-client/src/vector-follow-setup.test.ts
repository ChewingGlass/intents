import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58 } from "#/encoding";
import { guardCounter, guardRegistrations } from "#/vector-create-review";
import { followSetup } from "#/vector-follow-setup";

const key = (byte: number) => base58(new Uint8Array(32).fill(byte));
const PAYER = key(1);
const SYSTEM_WALLET = key(2);
const SCOPE = key(3);
const GUARDS = [
  { program: key(4), config: key(5) },
  { program: key(6), config: key(7) },
];

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

const follow = (follows: string | null) => ({
  intents: [{ interface: "chewing.glass/scope.follow@^1", inputs: { follows } }],
});

const setup = (plan: object, accounts: Record<string, Uint8Array>) =>
  followSetup(verifier, async (address) => accounts[address] ?? null, {
    plan,
    payer: PAYER,
    systemWallet: SYSTEM_WALLET,
  });

function scopeAccount(): Uint8Array {
  const data = new Uint8Array(384);
  data.set([212, 27, 141, 63, 221, 164, 102, 214]);
  data[8 + 109] = GUARDS.length;
  data.fill(4, 124, 156).fill(5, 156, 188).fill(6, 188, 220).fill(7, 220, 252);

  return data;
}

describe("followSetup", () => {
  it("is empty for a plan that follows no scope", async () => {
    expect(
      await setup({ intents: [{ interface: "chewing.glass/token.transfer@^1" }] }, {})
    ).toEqual([]);
    expect(await setup(follow(null), {})).toEqual([]);
  });

  it("registers the wallet with each guard that has no counter yet", async () => {
    const scope = { [SCOPE]: scopeAccount() };
    const all = guardRegistrations(
      verifier,
      { address: SCOPE, guards: GUARDS },
      PAYER,
      SYSTEM_WALLET
    );
    expect(await setup(follow(SCOPE), scope)).toEqual(all);

    const counters = GUARDS.map((guard) => guardCounter(verifier, SCOPE, guard, SYSTEM_WALLET));
    const held = { ...scope, [counters[0] ?? ""]: new Uint8Array(1) };
    expect(await setup(follow(SCOPE), held)).toEqual(all.slice(1));
  });

  it("refuses a scope that the page cannot read", async () => {
    await expect(setup(follow(SCOPE), {})).rejects.toThrow(/cannot read the followed scope/);
  });
});
