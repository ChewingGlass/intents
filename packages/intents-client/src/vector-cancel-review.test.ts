import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58 } from "#/encoding";
import { EXECUTE_DISCRIMINATOR } from "#/fee-only-execute";
import type { DecodedInstruction } from "#/v1-message";
import {
  relayLine,
  reviewVectorCancel,
  VectorCancelRefused,
  type VectorCancelRequest,
} from "#/vector-cancel-review";
import { DEVNET_VECTOR_PROGRAMS } from "#/vector-create-review";
import { type Account, account, PAYER, v1Message } from "./test-messages";

const PROGRAMS = DEVNET_VECTOR_PROGRAMS;
const WALLET = base58(new Uint8Array(32).fill(3));
const VAULT = base58(new Uint8Array(32).fill(4));
const LANE = base58(new Uint8Array(32).fill(6));
const ATTACKER = base58(new Uint8Array(32).fill(7));
const SYSVAR = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM = "11111111111111111111111111111111";
const FEE = 5_000n;

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

const text = (value: string) => new TextEncoder().encode(value);
const u16 = (value: number) => [value & 255, value >> 8];
const u32 = (value: number) => [...u16(value & 0xffff), (value >> 16) & 255, value >>> 24];
const lamports = (value: bigint) =>
  Array.from({ length: 8 }, (_, at) => Number((value >> BigInt(8 * at)) & 255n));

/// The relayed payment as `check-call` builds it, with the fields that a refusal test changes.
interface Relay {
  fee: bigint;
  steps?: number;
  /// The remaining accounts of `execute` after the own scope. The principal is the last one.
  principals?: string[];
  mode?: number;
  line?: string;
}

/// An `execute` with `steps` steps, whose principal is the last remaining account.
function executeOf(relay: Relay): DecodedInstruction {
  const ownScope = verifier.programAddress(PROGRAMS.registry, [text("scope"), fromBase58(VAULT)]);
  const principals = relay.principals ?? [VAULT];

  return {
    program: PROGRAMS.registry,
    accounts: [
      account(PAYER, true, true),
      account(VAULT, false, true),
      account(SYSTEM, false, false),
      account(ownScope, false, false),
      ...principals.map((address) => account(address, false, true)),
    ],
    data: Uint8Array.from([
      ...EXECUTE_DISCRIMINATOR,
      ...u32(relay.steps ?? 0),
      ...lamports(120n),
      ...lamports(60n),
      1,
      principals.length,
      1,
      ...lamports(relay.fee),
      ...u32(0),
      0,
    ]),
  };
}

function payments(relay: Relay | null): DecodedInstruction[] {
  if (relay === null) return [];

  const execute = executeOf(relay);

  return [
    {
      program: PROGRAMS.vector,
      accounts: [
        account(SYSVAR, false, false),
        account(WALLET, false, false),
        account(PROGRAMS.registry, false, false),
        ...execute.accounts,
      ],
      data: Uint8Array.from([
        1,
        1,
        relay.mode ?? 1,
        1,
        execute.accounts.length,
        ...u16(execute.data.length),
        ...execute.data,
      ]),
    },
  ];
}

/// The accounts and data of `Verify` after its nonce slot.
function verifyTail(relay: Relay | null, extra: string[]): { accounts: string[]; data: number[] } {
  if (relay === null) return { accounts: extra, data: [0, 3, 0, 0, 0, 0, 0, 0] };

  const pause = verifier.programAddress(PROGRAMS.ed25519Verifier, [text("pause")]);
  const executeAccounts = executeOf(relay).accounts.map(({ address }) => address);
  const line = text(relay.line ?? relayLine({ lamports: relay.fee, recipient: PAYER }));

  return {
    accounts: [pause, PROGRAMS.registry, ...new Set([...executeAccounts, PROGRAMS.registry])],
    data: [0, 4, 0, 0, ...u16(line.length), 0, 0, ...line],
  };
}

function build(lane: string | null, relay: Relay | null, extra: string[] = []) {
  const tail = verifyTail(relay, extra);
  const readonly = (address: string): Account => account(address, false, false);
  const verify: DecodedInstruction = {
    program: PROGRAMS.ed25519Verifier,
    accounts: [
      account(WALLET, false, true),
      readonly(base58(new Uint8Array(32).fill(255))),
      readonly(SYSVAR),
      account(lane ?? WALLET, false, true),
      ...tail.accounts.map(readonly),
    ],
    data: Uint8Array.from(tail.data),
  };
  const advance: DecodedInstruction = {
    program: PROGRAMS.vector,
    accounts: [
      account(WALLET, false, true),
      ...(lane === null ? [] : [account(lane, false, true)]),
      readonly(SYSVAR),
    ],
    data: Uint8Array.from([0, ...Array(8).fill(255)]),
  };

  return v1Message([verify, advance, ...payments(relay)]);
}

const request = (message: string, lane: string | null = null): VectorCancelRequest => ({
  programs: PROGRAMS,
  verifier: PROGRAMS.ed25519Verifier,
  wallet: WALLET,
  systemWallet: VAULT,
  lane,
  message: Uint8Array.from(atob(message), (char) => char.charCodeAt(0)),
});

const refuses = (message: string, lane: string | null = null) =>
  expect(() => reviewVectorCancel(verifier, request(message, lane))).toThrow(VectorCancelRefused);
const refusesFor = (message: string, reason: RegExp) =>
  expect(() => reviewVectorCancel(verifier, request(message))).toThrow(reason);

describe("reviewVectorCancel", () => {
  it("reads an unpaid cancel of the main nonce and of a lane", () => {
    expect(reviewVectorCancel(verifier, request(build(null, null)))).toEqual({
      feePayer: PAYER,
      relay: null,
    });
    expect(reviewVectorCancel(verifier, request(build(LANE, null), LANE)).relay).toBeNull();
  });

  it("reads the relay fee of a relayed cancel as the amount to the fee payer", () => {
    expect(reviewVectorCancel(verifier, request(build(null, { fee: FEE })))).toEqual({
      feePayer: PAYER,
      relay: { lamports: FEE, recipient: PAYER },
    });
    expect(
      reviewVectorCancel(verifier, request(build(LANE, { fee: FEE }), LANE)).relay?.lamports
    ).toBe(FEE);
  });

  it("refuses a cancel of another lane, a free fee and a name outside the cancel", () => {
    refuses(build(LANE, null));
    refuses(build(null, null), LANE);
    refuses(build(null, { fee: 0n }));
    refuses(build(null, null, [WALLET, VAULT]));
  });

  it("refuses an execute with a step, another principal or the fee payer inside it", () => {
    const payee = /pays from another account than the vault or to another payer/;

    refusesFor(build(null, { fee: FEE, steps: 1 }), /runs an execute that is not fee only/);
    refusesFor(build(null, { fee: FEE, principals: [VAULT, ATTACKER] }), payee);
    refusesFor(build(null, { fee: FEE, principals: [PAYER] }), payee);
  });

  it("refuses a payment that signs as the Vector account or a text other than the relay line", () => {
    const otherLine = relayLine({ lamports: FEE + 1n, recipient: PAYER });

    refusesFor(
      build(null, { fee: FEE, mode: 0 }),
      /runs something other than one registry execute/
    );
    refusesFor(build(null, { fee: FEE, line: otherLine }), /does not verify the relay line/);
  });
});

describe("relayLine", () => {
  it("renders the fee in SOL without trailing zeros", () => {
    expect(relayLine({ lamports: 5_000n, recipient: PAYER })).toBe(
      `Relay: 0.000005 SOL to ${PAYER}`
    );
    expect(relayLine({ lamports: 2_000_000_000n, recipient: PAYER })).toBe(
      `Relay: 2 SOL to ${PAYER}`
    );
  });
});
