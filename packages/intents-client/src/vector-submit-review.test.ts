import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58 } from "#/encoding";
import { account, PAYER, v1Message } from "#/test-messages";
import type { DecodedInstruction } from "#/v1-message";
import { DEVNET_VECTOR_PROGRAMS, type ExpectedInstruction } from "#/vector-create-review";
import {
  migrationSetups,
  reviewVectorSubmit,
  VectorSubmitRefused,
  type VectorSubmitRequest,
} from "#/vector-submit-review";

const PROGRAMS = DEVNET_VECTOR_PROGRAMS;
const OWNER = PAYER;
const address = (byte: number) => base58(new Uint8Array(32).fill(byte));
const WALLET = address(11);
const SYSTEM_WALLET = address(12);
const RECIPIENT = address(13);
const ATTACKER = address(3);
const BOUND_MESSAGE = address(14);
const BUFFER = address(15);
const PLACEHOLDER = address(255);
const SYSVAR = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM = "11111111111111111111111111111111";
const SIGNATURE = new Uint8Array(64).fill(6);
const ENVELOPE = Uint8Array.from([255, 115, 111, 108]);
const TEXT = [21, 22, 23];

/// Vector's `Verify` tag and an `Execute` head: the envelope length, the text length, two zeros.
const verifyHead = (envelopeLength: number) => [0, 1, envelopeLength, 0, TEXT.length, 0, 0, 0];

let verifier: Verifier;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
});

/// The Verify of a prepared text, with the message account unbound and an empty envelope.
function verify(messageAccount: string, data: number[], extra: string[] = []): DecodedInstruction {
  return {
    program: PROGRAMS.ed25519Verifier,
    accounts: [
      account(WALLET, false, true),
      account(messageAccount, false, false),
      account(SYSVAR, false, false),
      ...extra.map((each) => account(each, false, false)),
    ],
    data: Uint8Array.from(data),
  };
}

const advance: DecodedInstruction = {
  program: PROGRAMS.vector,
  accounts: [account(WALLET, false, true), account(SYSVAR, false, false)],
  data: Uint8Array.from([0, ...new Array(8).fill(255)]),
};

/// A Passthrough whose inner call moves `lamports` from the system wallet to `recipient`.
function passthrough(recipient = RECIPIENT, lamports = 5): DecodedInstruction {
  return {
    program: PROGRAMS.vector,
    accounts: [
      account(SYSVAR, false, false),
      account(WALLET, false, false),
      account(SYSTEM, false, false),
      account(SYSTEM_WALLET, false, true),
      account(recipient, false, true),
    ],
    data: Uint8Array.from([1, 1, 1, 1, 2, 12, 0, 2, 0, 0, 0, lamports, 0, 0, 0, 0, 0, 0, 0]),
  };
}

const preparedVerify = (extra: string[] = []) =>
  verify(PLACEHOLDER, [...verifyHead(0), ...TEXT], extra);

/// The Verify that `submit` builds: the bound message account, the envelope and the signature.
const signedVerify = (
  envelope = ENVELOPE,
  signature: Uint8Array = SIGNATURE,
  extra: string[] = []
) =>
  verify(
    BOUND_MESSAGE,
    [...verifyHead(envelope.length), ...envelope, ...TEXT, ...signature],
    extra
  );

function request(
  submitted: DecodedInstruction[],
  options: Parameters<typeof v1Message>[1] = {}
): VectorSubmitRequest {
  return {
    prepared: v1Message([preparedVerify(), advance, passthrough()], { payer: OWNER }),
    submitted: v1Message(submitted, { payer: OWNER, ...options }),
    signature: SIGNATURE,
    envelope: ENVELOPE,
    signatureBuffer: null,
    setups: [[]],
  };
}

const honest = () => [signedVerify(), advance, passthrough()];
const drain: DecodedInstruction = {
  program: SYSTEM,
  accounts: [account(OWNER, true, true), account(ATTACKER, false, true)],
  data: Uint8Array.from([2, 0, 0, 0, 0, 202, 154, 59, 0, 0, 0, 0]),
};
const refuses = (submit: VectorSubmitRequest, reason: RegExp) =>
  expect(() => reviewVectorSubmit(submit)).toThrow(reason);

describe("reviewVectorSubmit accepts", () => {
  it("the prepared message with the envelope and the inline signature", () => {
    expect(() => reviewVectorSubmit(request(honest()))).not.toThrow();
  });

  it("the raw text without an envelope", () => {
    const raw = request([signedVerify(new Uint8Array()), advance, passthrough()]);

    expect(() => reviewVectorSubmit({ ...raw, envelope: new Uint8Array() })).not.toThrow();
  });

  it("an ML-DSA-44 Verify that reads the signature from the payer's buffer", () => {
    const buffered = {
      ...request([
        signedVerify(new Uint8Array(), new Uint8Array(), [BUFFER]),
        advance,
        passthrough(),
      ]),
      prepared: v1Message([preparedVerify([BUFFER]), advance, passthrough()], { payer: OWNER }),
      envelope: new Uint8Array(),
      signatureBuffer: BUFFER,
    };

    expect(() => reviewVectorSubmit(buffered)).not.toThrow();
  });

  it("a Migrate setup that the page built, before the Verify", async () => {
    const setups = await migrationSetups(verifier, PROGRAMS, { kind: "own" }, OWNER, SYSTEM_WALLET);
    const [, [ownScope] = []] = setups;
    if (ownScope === undefined) throw new Error("setup");

    expect(() => reviewVectorSubmit({ ...request([ownScope, ...honest()]), setups })).not.toThrow();
    expect(() => reviewVectorSubmit({ ...request(honest()), setups })).not.toThrow();
  });
});

describe("reviewVectorSubmit refuses", () => {
  it("an extra transfer instruction after or before the Verify", () => {
    refuses(request([...honest(), drain]), /other instructions than the reviewed/);
    refuses(
      { ...request([drain, ...honest()]), setups: [[], [{ ...advance, name: "other" }]] },
      /instruction 1 is not the reviewed one/
    );
  });

  it("an extra signer", () => {
    refuses(request(honest(), { extraSigner: true }), /other accounts or roles/);
  });

  it("a changed amount", () => {
    refuses(request([signedVerify(), advance, passthrough(RECIPIENT, 6)]), /instruction 3/);
  });

  it("a changed recipient", () => {
    refuses(request([signedVerify(), advance, passthrough(ATTACKER)]), /instruction 3/);
  });

  it("another fee payer", () => {
    refuses(request(honest(), { payer: ATTACKER }), /another fee payer/);
  });

  it("a writable or signer role that the reviewed message does not give", () => {
    const writableSysvar = {
      ...advance,
      accounts: [account(WALLET, false, true), account(SYSVAR, false, true)],
    };

    refuses(request([signedVerify(), writableSysvar, passthrough()]), /other accounts or roles/);
  });

  it("a wrong program id", () => {
    refuses(
      request([signedVerify(), { ...advance, program: ATTACKER }, passthrough()]),
      /instruction 2/
    );
    refuses(
      request([{ ...signedVerify(), program: PROGRAMS.mlDsa44Verifier }, advance, passthrough()]),
      /instruction 1/
    );
  });

  it("another signature, another envelope, or a signature inline beside the buffer", () => {
    refuses(
      request([signedVerify(ENVELOPE, new Uint8Array(64).fill(7)), advance, passthrough()]),
      /instruction 1/
    );
    refuses(request([signedVerify(Uint8Array.of(1)), advance, passthrough()]), /instruction 1/);
    refuses(
      {
        ...request([signedVerify(new Uint8Array(), SIGNATURE, [BUFFER]), advance, passthrough()]),
        prepared: v1Message([preparedVerify([BUFFER]), advance, passthrough()], { payer: OWNER }),
        envelope: new Uint8Array(),
        signatureBuffer: BUFFER,
      },
      /instruction 1/
    );
  });

  it("a prepared Verify whose head already holds an envelope", () => {
    const enveloped = verify(PLACEHOLDER, [...verifyHead(1), 0, ...TEXT]);
    const prepared = v1Message([enveloped, advance, passthrough()], { payer: OWNER });

    refuses({ ...request(honest()), prepared }, /no empty envelope/);
  });

  it("a priority fee, and bytes that are no v1 message", () => {
    refuses(request(honest(), { priorityFee: 1n }), /outside the page's bounds/);
    refuses({ ...request(honest()), submitted: "AAAA" }, /does not decode/);
  });

  it("a Migrate setup that the page did not build", async () => {
    const setups = await migrationSetups(verifier, PROGRAMS, { kind: "own" }, OWNER, SYSTEM_WALLET);
    const [, [ownScope] = []] = setups;
    if (ownScope === undefined) throw new Error("setup");
    const elsewhere: ExpectedInstruction = {
      ...ownScope,
      accounts: ownScope.accounts.map((each, at) =>
        at === 3 ? account(ATTACKER, false, true) : each
      ),
    };

    refuses({ ...request([elsewhere, ...honest()]), setups }, /instruction 1/);
    refuses({ ...request([ownScope, ...honest()]), setups: [[]] }, /other instructions/);
  });

  it("with an error that names the refusal type", () => {
    expect(() => reviewVectorSubmit(request([...honest(), drain]))).toThrow(VectorSubmitRefused);
  });
});

describe("migrationSetups", () => {
  it("offers no setup for an unguarded shared scope, and the registration for a guarded one", async () => {
    const shared = { kind: "shared", address: address(20) } as const;
    const guard = { program: address(21), config: address(22) };

    expect(
      await migrationSetups(verifier, PROGRAMS, { ...shared, guard: null }, OWNER, SYSTEM_WALLET)
    ).toEqual([[]]);
    const guarded = await migrationSetups(
      verifier,
      PROGRAMS,
      { ...shared, guard },
      OWNER,
      SYSTEM_WALLET
    );

    expect(guarded.map((choice) => choice.map(({ program }) => program))).toEqual([
      [],
      [guard.program],
    ]);
    const counter = verifier.programAddress(guard.program, [
      new TextEncoder().encode("breaker"),
      fromBase58(shared.address),
      fromBase58(SYSTEM_WALLET),
    ]);

    expect(guarded[1]?.[0]?.accounts[4]?.address).toBe(counter);
  });
});
