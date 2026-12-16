import { readFileSync } from "node:fs";
import { Verifier } from "@intents/verifier";
import { beforeAll, describe, expect, it } from "vitest";
import { base58, fromBase58 } from "#/encoding";
import { account, PAYER, v1Message } from "#/test-messages";
import type { DecodedInstruction } from "#/v1-message";
import { DEVNET_VECTOR_PROGRAMS } from "#/vector-create-review";
import {
  reviewSignatureBuffer,
  SignatureBufferRefused,
  type SignatureBufferRequest,
} from "#/vector-signature-buffer-review";

const VERIFIER = DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier;
const SYSTEM = "11111111111111111111111111111111";
const ATTACKER = base58(new Uint8Array(32).fill(3));
const SIGNATURE = Uint8Array.from({ length: 2_420 }, (_, at) => (at * 13 + 1) & 255);

let verifier: Verifier;
let buffer: string;

beforeAll(async () => {
  verifier = await Verifier.load(
    readFileSync(new URL("../../intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  buffer = verifier.programAddress(VERIFIER, [
    new TextEncoder().encode("signature"),
    fromBase58(PAYER),
  ]);
});

/// A buffer call as `tooling/service/src/services/vectors/buffer.rs` builds it.
function call(data: number[], bufferAddress = buffer, program = VERIFIER): DecodedInstruction {
  return {
    program,
    accounts: [account(PAYER, true, true), account(bufferAddress, false, true)],
    data: Uint8Array.from(data),
  };
}

function writes(signature = SIGNATURE, bufferAddress = buffer): DecodedInstruction[] {
  return [0, 800, 1600, 2400].map((offset) => {
    const part = [...signature.slice(offset, offset + 800)];
    const length = [part.length & 255, part.length >> 8, 0, 0];

    return call([0x86, offset & 255, offset >> 8, ...length, ...part], bufferAddress);
  });
}

const open = (): DecodedInstruction => ({
  ...call([0x85]),
  accounts: [...call([0x85]).accounts, account(SYSTEM, false, false)],
});
const close = (bufferAddress = buffer): DecodedInstruction => call([0x87], bufferAddress);
const drain: DecodedInstruction = {
  program: SYSTEM,
  accounts: [account(PAYER, true, true), account(ATTACKER, false, true)],
  data: Uint8Array.from([2, 0, 0, 0, 0, 202, 154, 59, 0, 0, 0, 0]),
};

function request(fill: DecodedInstruction[], closing: DecodedInstruction[] = [close()]) {
  return {
    verifier: VERIFIER,
    writer: PAYER,
    signature: SIGNATURE,
    fill: [v1Message(fill)],
    close: v1Message(closing),
  } satisfies SignatureBufferRequest;
}

const refuses = (buffered: SignatureBufferRequest, reason: RegExp) =>
  expect(() => reviewSignatureBuffer(verifier, buffered)).toThrow(reason);

describe("reviewSignatureBuffer accepts", () => {
  it("the writes into a buffer that exists, and the close", () => {
    expect(reviewSignatureBuffer(verifier, request(writes()))).toBe(buffer);
  });

  it("the open and the writes into a new buffer", () => {
    expect(reviewSignatureBuffer(verifier, request([open(), ...writes()]))).toBe(buffer);
  });
});

describe("reviewSignatureBuffer refuses", () => {
  it("an extra transfer instruction in the fill or in the close", () => {
    refuses(request([...writes(), drain]), /not the expected signature buffer open/);
    refuses(request([open(), ...writes(), drain]), /holds 6 instructions/);
    refuses(request(writes(), [close(), drain]), /holds 2 instructions/);
  });

  it("an extra signer", () => {
    refuses(
      { ...request(writes()), fill: [v1Message(writes(), { extraSigner: true })] },
      /signed by the payer alone/
    );
  });

  it("a write of other signature bytes", () => {
    const other = SIGNATURE.map((byte) => byte ^ 1);

    refuses(request(writes(other)), /not the expected signature buffer write/);
  });

  it("another buffer address", () => {
    refuses(request(writes(SIGNATURE, ATTACKER)), /not the expected signature buffer write/);
  });

  it("a close of another buffer, or a close that names another destination", () => {
    refuses(request(writes(), [close(ATTACKER)]), /not the expected signature buffer close/);
    const elsewhere = {
      ...close(),
      accounts: [...close().accounts, account(ATTACKER, false, true)],
    };

    refuses(request(writes(), [elsewhere]), /not the expected signature buffer close/);
  });

  it("a wrong program id", () => {
    const [first, ...rest] = writes();
    if (first === undefined) throw new Error("setup");

    refuses(request([{ ...first, program: ATTACKER }, ...rest]), /not the expected/);
    refuses(request(writes(), [call([0x87], buffer, ATTACKER)]), /not the expected/);
  });

  it("a payer other than the writer, and a priority fee", () => {
    refuses(
      { ...request(writes()), close: v1Message([close()], { payer: ATTACKER }) },
      /signed by the payer alone/
    );
    refuses(
      { ...request(writes()), fill: [v1Message(writes(), { priorityFee: 1n })] },
      /outside the page's bounds/
    );
  });

  it("a second fill message, a missing close, or a signature that is not ML-DSA-44", () => {
    refuses({ ...request(writes()), fill: [v1Message(writes()), v1Message(writes())] }, /one fill/);
    refuses({ ...request(writes()), close: null }, /one close/);
    refuses({ ...request(writes()), signature: new Uint8Array(64) }, /not an ML-DSA-44/);
  });

  it("with an error that names the refusal type", () => {
    expect(() => reviewSignatureBuffer(verifier, request([...writes(), drain]))).toThrow(
      SignatureBufferRefused
    );
  });
});
