import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58 } from "#/encoding";
import type { DecodedInstruction } from "#/v1-message";
import {
  reviewVectorCancel,
  VectorCancelRefused,
  type VectorCancelRequest,
} from "#/vector-cancel-review";
import { DEVNET_VECTOR_PROGRAMS } from "#/vector-create-review";
import { account, PAYER, v1Message } from "./test-messages";

const PROGRAMS = DEVNET_VECTOR_PROGRAMS;
const WALLET = base58(new Uint8Array(32).fill(3));
const VAULT = base58(new Uint8Array(32).fill(4));
const LANE = base58(new Uint8Array(32).fill(6));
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
const lamports = (value: bigint) =>
  Array.from({ length: 8 }, (_, at) => Number((value >> BigInt(8 * at)) & 255n));

function build(lane: string | null, relay: bigint | null, extra: string[] = []) {
  const nonce = lane ?? WALLET;
  const verify: DecodedInstruction = {
    program: PROGRAMS.ed25519Verifier,
    accounts: [
      account(WALLET, false, true),
      account(base58(new Uint8Array(32).fill(255)), false, false),
      account(SYSVAR, false, false),
      account(nonce, false, true),
      ...(relay === null
        ? extra
        : [
            verifier.programAddress(PROGRAMS.ed25519Verifier, [text("pause")]),
            verifier.programAddress(PROGRAMS.registry, [text("scope"), fromBase58(VAULT)]),
          ]
      ).map((address) => account(address, false, false)),
    ],
    data: new Uint8Array(11),
  };
  const advance: DecodedInstruction = {
    program: PROGRAMS.vector,
    accounts: [
      account(WALLET, false, true),
      ...(lane === null ? [] : [account(lane, false, true)]),
      account(SYSVAR, false, false),
    ],
    data: Uint8Array.from([0, ...Array(8).fill(255)]),
  };
  const payment: DecodedInstruction[] =
    relay === null
      ? []
      : [
          {
            program: PROGRAMS.vector,
            accounts: [
              account(SYSVAR, false, false),
              account(WALLET, false, false),
              account(SYSTEM, false, false),
              account(VAULT, false, true),
              account(PAYER, true, true),
            ],
            data: Uint8Array.from([1, 1, 1, 1, 2, 12, 0, 2, 0, 0, 0, ...lamports(relay)]),
          },
        ];

  return v1Message([verify, advance, ...payment]);
}

const request = (message: string, lane: string | null = null): VectorCancelRequest => ({
  programs: PROGRAMS,
  verifier: PROGRAMS.ed25519Verifier,
  wallet: WALLET,
  systemWallet: VAULT,
  lane,
  message: Uint8Array.from(atob(message), (char) => char.charCodeAt(0)),
});

describe("reviewVectorCancel", () => {
  it("reads an unpaid cancel of the main nonce and of a lane", () => {
    expect(reviewVectorCancel(verifier, request(build(null, null)))).toEqual({
      feePayer: PAYER,
      relay: null,
    });
    expect(reviewVectorCancel(verifier, request(build(LANE, null), LANE)).relay).toBeNull();
  });

  it("reads the relay fee of a relayed cancel as the amount to the fee payer", () => {
    expect(reviewVectorCancel(verifier, request(build(null, FEE)))).toEqual({
      feePayer: PAYER,
      relay: { lamports: FEE, recipient: PAYER },
    });
    expect(reviewVectorCancel(verifier, request(build(LANE, FEE), LANE)).relay?.lamports).toBe(FEE);
  });

  it("refuses a cancel of another lane, a free fee and a name outside the cancel", () => {
    const refuses = (message: string, lane: string | null = null) =>
      expect(() => reviewVectorCancel(verifier, request(message, lane))).toThrow(
        VectorCancelRefused
      );

    refuses(build(LANE, null));
    refuses(build(null, null), LANE);
    refuses(build(null, 0n));
    refuses(build(null, null, [WALLET, VAULT]));
  });
});
