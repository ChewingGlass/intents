import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58 } from "#/encoding";
import { v1Message } from "#/test-messages";
import type { DecodedInstruction } from "#/v1-message";
import { DEVNET_VECTOR_PROGRAMS, VectorCreateRefused } from "#/vector-create-review";
import {
  reviewScopeSetup,
  SCOPE_GUARD_PROGRAM,
  type ScopeSetupRequest,
} from "#/vector-setup-review";
import setups from "./fixtures/hosted-setups.json";

const OWNER = base58(new Uint8Array(32).fill(7));
const OTHER = base58(new Uint8Array(32).fill(8));

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

const request = (
  fixture: (typeof setups)["guarded"] | (typeof setups)["unguarded"],
  messages: readonly string[] = fixture.answer.messageBytes
): ScopeSetupRequest => ({
  programs: DEVNET_VECTOR_PROGRAMS,
  guardProgram: SCOPE_GUARD_PROGRAM,
  owner: fixture.request.owner,
  scopeIndex: fixture.request.scopeIndex,
  walletIndex: fixture.request.walletIndex,
  rules: fixture.request.rules,
  guardLamports:
    fixture.request.guardLamports === null ? null : BigInt(fixture.request.guardLamports),
  messages,
});

describe("reviewScopeSetup accepts the setup that the hosted service compiled", () => {
  it.each(["guarded", "unguarded"] as const)("with %s scope", async (name) => {
    const fixture = setups[name];
    const reviewed = await reviewScopeSetup(verifier, request(fixture));

    expect(reviewed).toMatchObject({
      wallet: fixture.answer.wallet,
      systemWallet: fixture.answer.systemWallet,
      scope: fixture.answer.scope,
    });
  });
});

/// The expected instructions, decoded from the hosted messages so that a test can change one part.
/// A message that the test rebuilds holds the same accounts, so only the changed part differs.
async function decoded(name: "guarded" | "unguarded"): Promise<DecodedInstruction[][]> {
  const { decodeV1Message } = await import("#/v1-message");
  const { fromBase64 } = await import("#/encoding");

  return setups[name].answer.messageBytes.map(
    (message) => decodeV1Message(fromBase64(message)).instructions
  );
}

const rebuilt = (payer: string, groups: readonly DecodedInstruction[][]) =>
  groups.map((group) => v1Message(group, { payer }));

const refuses = (value: ScopeSetupRequest, reason: RegExp) =>
  expect(reviewScopeSetup(verifier, value)).rejects.toThrow(reason);

describe("reviewScopeSetup", () => {
  it("accepts messages that it rebuilds from the same instructions", async () => {
    const groups = await decoded("guarded");

    await expect(
      reviewScopeSetup(
        verifier,
        request(setups.guarded, rebuilt(setups.guarded.request.owner, groups))
      )
    ).resolves.toBeDefined();
  });

  it("refuses an answer that does not match the page's request", async () => {
    const own = request(setups.guarded);

    await refuses({ ...own, guardLamports: 1_000_000_001n }, /guard configuration/);
    await refuses({ ...own, guardLamports: null }, /page expects 2/);
    await refuses({ ...own, rules: ["org:other"] }, /scope_create/);
    await refuses({ ...own, rules: [...own.rules, "extra"] }, /scope_create/);
    await refuses({ ...own, scopeIndex: own.scopeIndex + 1 }, /not the expected/);
    await refuses({ ...own, walletIndex: own.walletIndex + 1 }, /not the expected/);
    await refuses({ ...own, owner: OWNER }, /not signed by the payer alone|not the expected/);
  });

  it("refuses a changed address, authority or amount", async () => {
    const owner = setups.guarded.request.owner;
    const groups = await decoded("guarded");
    const finish = groups[2] ?? [];
    const change = (at: number, update: (instruction: DecodedInstruction) => DecodedInstruction) =>
      groups.map((group, position) =>
        position === 2
          ? group.map((instruction, index) => (index === at ? update(instruction) : instruction))
          : group
      );
    const swapped = (instruction: DecodedInstruction): DecodedInstruction => ({
      ...instruction,
      accounts: instruction.accounts.map((account, at) =>
        at === 1 ? { ...account, address: OTHER } : account
      ),
    });
    const flipped = (instruction: DecodedInstruction): DecodedInstruction => ({
      ...instruction,
      data: Uint8Array.from(instruction.data, (byte, at) =>
        at === instruction.data.length - 1 ? byte ^ 1 : byte
      ),
    });
    expect(finish).toHaveLength(5);

    for (const groupsChanged of [
      change(0, swapped),
      change(1, swapped),
      change(2, flipped),
      change(3, flipped),
      change(4, swapped),
      change(4, flipped),
    ]) {
      await refuses(request(setups.guarded, rebuilt(owner, groupsChanged)), /not the expected/);
    }

    const configure = groups.map((group, position) =>
      position === 1 ? group.map(flipped) : group
    );
    await refuses(request(setups.guarded, rebuilt(owner, configure)), /guard configuration/);
  });

  it("refuses an extra instruction, a reordered instruction, another signer and a priority fee", async () => {
    const owner = setups.guarded.request.owner;
    const groups = await decoded("guarded");
    const [create, configure, finish] = groups;
    const extra = create?.[0];
    if (
      create === undefined ||
      configure === undefined ||
      finish === undefined ||
      extra === undefined
    ) {
      throw new Error("the fixture holds three messages");
    }

    await refuses(
      request(setups.guarded, rebuilt(owner, [[...create, extra], configure, finish])),
      /holds 2 instructions/
    );
    await refuses(
      request(setups.guarded, rebuilt(owner, [create, configure, [...finish].reverse()])),
      /not the expected/
    );
    await refuses(
      request(
        setups.guarded,
        rebuilt(owner, [
          create,
          configure,
          [finish[1] ?? extra, finish[0] ?? extra, ...finish.slice(2)],
        ])
      ),
      /not the expected/
    );
    await refuses(
      request(setups.guarded, [
        v1Message(create, { payer: owner, extraSigner: true }),
        v1Message(configure, { payer: owner }),
        v1Message(finish, { payer: owner }),
      ]),
      /payer alone/
    );
    await refuses(
      request(setups.guarded, [
        v1Message(create, { payer: owner }),
        v1Message(configure, { payer: owner, priorityFee: 1n }),
        v1Message(finish, { payer: owner }),
      ]),
      /budget/
    );
  });

  it("refuses a missing message, a repeated message and bytes that are no message", async () => {
    const own = request(setups.guarded);

    await refuses({ ...own, messages: own.messages.slice(0, 2) }, /expects 3/);
    await refuses({ ...own, messages: [...own.messages, own.messages[0] ?? ""] }, /expects 3/);
    await refuses({ ...own, messages: ["AAAA", ...own.messages.slice(1)] }, /does not decode/);
  });

  it("refuses a request that the service itself refuses", async () => {
    const own = request(setups.guarded);

    await refuses({ ...own, guardLamports: 0n }, /positive/);
    await refuses({ ...own, guardLamports: 1n << 64n }, /positive/);
    await refuses({ ...own, rules: Array.from({ length: 9 }, () => "a") }, /up to 8/);
    await refuses({ ...own, scopeIndex: 65_536 }, /u16/);
    expect(new VectorCreateRefused("x")).toBeInstanceOf(Error);
  });
});
