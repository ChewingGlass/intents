// The page's review of the messages that fill and close an ML-DSA-44 owner's signature buffer. The
// service builds them and the page payer signs them, so the page builds the messages it expects from
// the owner's signature and the payer's address, and it refuses any difference.

import { fromBase58, fromBase64 } from "#/encoding";
import { concat } from "#/transaction-layout";
import { decodeV1Message } from "#/v1-message";
import {
  type AddressDeriver,
  type ExpectedInstruction,
  readonly,
  reviewMessage,
  SYSTEM_PROGRAM,
  signerWritable,
  utf8,
  VectorCreateRefused,
  writable,
} from "#/vector-create-review";

const OPEN = 0x85;
const WRITE = 0x86;
const CLOSE = 0x87;
const ML_DSA_44_SIGNATURE_BYTES = 2_420;
/// The part length of one write. It is `WRITE_LEN` in `tooling/service/src/services/vectors/buffer.rs`.
const WRITE_PART_BYTES = 800;

export class SignatureBufferRefused extends Error {
  constructor(reason: string) {
    super(`The service's signature buffer transaction is refused: ${reason}`);
    this.name = "SignatureBufferRefused";
  }
}

export interface SignatureBufferRequest {
  /// The ML-DSA-44 verifier, which owns the buffer.
  verifier: string;
  /// The page payer, which signs and pays each message and gets the rent back at the close.
  writer: string;
  /// The owner's signature of the reviewed text.
  signature: Uint8Array;
  /// The base64 v1 messages of the service's answer.
  fill: readonly string[];
  close: string | null;
}

/// Derives the writer's buffer, then compares the fill and the close with the messages that write
/// the owner's signature into it and give its rent back to the writer. Throws
/// `SignatureBufferRefused` on any difference. Answers the buffer address.
export function reviewSignatureBuffer(
  deriver: AddressDeriver,
  request: SignatureBufferRequest
): string {
  const { verifier, writer, signature, close } = request;
  if (signature.length !== ML_DSA_44_SIGNATURE_BYTES)
    throw new SignatureBufferRefused("the owner signature is not an ML-DSA-44 signature");

  const [fill, ...more] = request.fill;
  if (fill === undefined || more.length > 0 || close === null)
    throw new SignatureBufferRefused("it is not one fill message and one close message");

  const buffer = signatureBufferOf(deriver, verifier, writer);
  const call = (name: string, data: Uint8Array, extra: ExpectedInstruction["accounts"] = []) => ({
    name: `signature buffer ${name}`,
    program: verifier,
    accounts: [signerWritable(writer), writable(buffer), ...extra],
    data,
  });
  const writes = parts(signature).map((part, index) =>
    call(
      "write",
      concat([Uint8Array.of(WRITE), u16(index * WRITE_PART_BYTES), u32(part.length), part])
    )
  );
  const open = call("open", Uint8Array.of(OPEN), [readonly(SYSTEM_PROGRAM)]);

  // The service opens the buffer only when it does not exist yet.
  const opens = instructionCount(fill) === writes.length + 1;
  refusing(() => reviewMessage(0, fill, writer, opens ? [open, ...writes] : writes));
  refusing(() => reviewMessage(1, close, writer, [call("close", Uint8Array.of(CLOSE))]));

  return buffer;
}

/// The buffer that `writer` writes for `verifier`, as `signature_buffer` in `check-call` derives it.
export function signatureBufferOf(
  deriver: AddressDeriver,
  verifier: string,
  writer: string
): string {
  return deriver.programAddress(verifier, [utf8("signature"), fromBase58(writer)]);
}

const parts = (signature: Uint8Array): Uint8Array[] =>
  Array.from({ length: Math.ceil(signature.length / WRITE_PART_BYTES) }, (_, index) =>
    signature.slice(index * WRITE_PART_BYTES, (index + 1) * WRITE_PART_BYTES)
  );

/// The instruction count of a message, or `-1` for bytes that do not decode. `reviewMessage` then
/// refuses the message with the reason.
function instructionCount(encoded: string): number {
  try {
    return decodeV1Message(fromBase64(encoded)).instructions.length;
  } catch {
    return -1;
  }
}

function refusing(review: () => void): void {
  try {
    review();
  } catch (error) {
    if (error instanceof VectorCreateRefused) throw new SignatureBufferRefused(error.reason);

    throw error;
  }
}

function u16(value: number): Uint8Array {
  const bytes = new Uint8Array(2);
  new DataView(bytes.buffer).setUint16(0, value, true);

  return bytes;
}

function u32(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  new DataView(bytes.buffer).setUint32(0, value, true);

  return bytes;
}
