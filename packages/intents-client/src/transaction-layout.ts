// The layout of a transaction by message version. A legacy or v0 transaction writes its signatures
// before the message, and a v1 transaction writes them after it. This module holds no browser state,
// so a page and a test import it alike.

import { base58 } from "#/encoding";

export type Presigned = { address: string; signature: Uint8Array }[];

/// The transaction of `message` with the signatures of `presigned` in place and an empty slot for
/// each other signer. The layout is the one of the message version.
export function unsignedTransaction(message: Uint8Array, presigned: Presigned): Uint8Array {
  const layout = transactionLayout(message);

  return layout.wire(layout.signers.map((signer) => presignedFor(signer, presigned)));
}

/// The addresses that sign the transaction of `message`, in its order.
export function signerAddresses(message: Uint8Array): string[] {
  return transactionLayout(message).signers.map(base58);
}

export function presignedFor(signer: Uint8Array, presigned: Presigned) {
  const address = base58(signer);

  return presigned.find((entry) => entry.address === address)?.signature ?? new Uint8Array(64);
}

export interface TransactionLayout {
  message: Uint8Array;
  signers: Uint8Array[];
  wire: (signatures: Uint8Array[]) => Uint8Array;
  messageOf: (transaction: Uint8Array) => Uint8Array;
  signatureOf: (transaction: Uint8Array, position: number) => Uint8Array;
}

const V0_PREFIX = 0x80;
const V1_PREFIX = 0x81;
/// The prefix, the header, the config mask, the blockhash, and the two counts of a v1 message.
const V1_KEYS_OFFSET = 42;
/// The prefix, the header, and the config mask of a v1 message come before its blockhash.
const V1_BLOCKHASH_OFFSET = 8;
const BLOCKHASH_LENGTH = 32;

/// A copy of the legacy, v0 or v1 `message` with `blockhash` as its recent blockhash. A signer whose
/// node does not know the old blockhash signs the copy again.
export function withBlockhash(message: Uint8Array, blockhash: Uint8Array): Uint8Array {
  if (blockhash.length !== BLOCKHASH_LENGTH) throw new Error("a blockhash has 32 bytes");

  const copy = Uint8Array.from(message);
  copy.set(blockhash, blockhashOffset(message));

  return copy;
}

function blockhashOffset(message: Uint8Array): number {
  if (message[0] === V1_PREFIX) return V1_BLOCKHASH_OFFSET;

  const header = message[0] === V0_PREFIX ? 1 : 0;
  const keysLength = shortVecLength(message, header + 3);
  const keys = shortVecValue(message, header + 3, keysLength);

  return header + 3 + keysLength + keys * 32;
}

/// A legacy or v0 transaction writes its signatures before the message, with their count, and a v1
/// transaction writes them after it.
export function transactionLayout(message: Uint8Array): TransactionLayout {
  const signers = signersOf(message);
  const signaturesLength = signers.length * 64;

  if (message[0] === V1_PREFIX) {
    return {
      message,
      signers,
      wire: (signatures) => concat([message, ...signatures]),
      messageOf: (transaction) => transaction.subarray(0, transaction.length - signaturesLength),
      signatureOf: (transaction, position) =>
        transaction.slice(message.length + position * 64, message.length + (position + 1) * 64),
    };
  }

  const count = shortVec(signers.length);
  const start = count.length;

  return {
    message,
    signers,
    wire: (signatures) => concat([count, ...signatures, message]),
    messageOf: (transaction) => transaction.subarray(start + signaturesLength),
    signatureOf: (transaction, position) =>
      transaction.slice(start + position * 64, start + (position + 1) * 64),
  };
}

function signersOf(message: Uint8Array): Uint8Array[] {
  const versioned = message[0] === V0_PREFIX ? 1 : 0;
  const v1 = message[0] === V1_PREFIX;
  const header = v1 ? 1 : versioned;
  const required = message[header] ?? 0;
  const keysAt = v1 ? V1_KEYS_OFFSET : header + 3 + shortVecLength(message, header + 3);

  return Array.from({ length: required }, (_, index) =>
    message.slice(keysAt + index * 32, keysAt + (index + 1) * 32)
  );
}

function shortVec(value: number): Uint8Array {
  const bytes: number[] = [];

  for (let rest = value; ; rest >>= 7) {
    if (rest < 0x80) {
      bytes.push(rest);

      return Uint8Array.from(bytes);
    }

    bytes.push((rest & 0x7f) | 0x80);
  }
}

/// The number of bytes of the compact length at `offset`.
function shortVecLength(bytes: Uint8Array, offset: number): number {
  const ends = [0, 1, 2].findIndex((index) => ((bytes[offset + index] ?? 0) & 0x80) === 0);

  return ends < 0 ? 3 : ends + 1;
}

function shortVecValue(bytes: Uint8Array, offset: number, length: number): number {
  return Array.from(bytes.subarray(offset, offset + length)).reduce(
    (total, byte, index) => total | ((byte & 0x7f) << (7 * index)),
    0
  );
}

export function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((length, part) => length + part.length, 0));
  parts.reduce((offset, part) => {
    out.set(part, offset);

    return offset + part.length;
  }, 0);

  return out;
}

export function equal(left: Uint8Array, right: Uint8Array): boolean {
  return left.length === right.length && left.every((byte, index) => byte === right[index]);
}
