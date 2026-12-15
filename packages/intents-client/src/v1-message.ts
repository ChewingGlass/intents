// A decoder for v1 messages, the format that the service compiles. It refuses every byte that the
// layout does not account for, so a message decodes to one reading only.

import { base58 } from "#/encoding";

export interface DecodedAccount {
  address: string;
  signer: boolean;
  writable: boolean;
}

export interface DecodedInstruction {
  program: string;
  accounts: DecodedAccount[];
  data: Uint8Array;
}

/// The values that the config mask sets. A value that the mask leaves out is `null`.
export interface DecodedConfig {
  priorityFee: bigint | null;
  computeUnitLimit: number | null;
  loadedAccountsDataSizeLimit: number | null;
  heapSize: number | null;
}

export interface DecodedV1Message {
  signerCount: number;
  config: DecodedConfig;
  /// The first account is the fee payer. A role holds for the whole message, not for one instruction.
  accounts: DecodedAccount[];
  instructions: DecodedInstruction[];
}

const V1_PREFIX = 0x81;
const MASK_PRIORITY_FEE = 0b11;
const MASK_COMPUTE_UNIT_LIMIT = 0b100;
const MASK_LOADED_ACCOUNTS_DATA_SIZE = 0b1000;
const MASK_HEAP_SIZE = 0b10000;
const KNOWN_MASK_BITS =
  MASK_PRIORITY_FEE | MASK_COMPUTE_UNIT_LIMIT | MASK_LOADED_ACCOUNTS_DATA_SIZE | MASK_HEAP_SIZE;

/// A cursor over the message bytes. Every read checks the bound.
class Reader {
  #at = 0;
  readonly #bytes: Uint8Array;

  constructor(bytes: Uint8Array) {
    this.#bytes = bytes;
  }

  take(length: number): Uint8Array {
    const next = this.#at + length;
    if (next > this.#bytes.length) throw new Error("The message ends before its layout does.");
    const taken = this.#bytes.slice(this.#at, next);
    this.#at = next;

    return taken;
  }

  byte(): number {
    return this.take(1)[0] ?? 0;
  }

  view(length: number): DataView {
    const taken = this.take(length);

    return new DataView(taken.buffer, taken.byteOffset, taken.byteLength);
  }

  finish(): void {
    if (this.#at !== this.#bytes.length) throw new Error("The message has bytes after its layout.");
  }
}

/// The accounts, config and instructions of a v1 message. Throws on a message of another version,
/// an unknown config bit, a count that the header contradicts, or a trailing byte.
export function decodeV1Message(message: Uint8Array): DecodedV1Message {
  const reader = new Reader(message);
  if (reader.byte() !== V1_PREFIX) throw new Error("The message is not a v1 message.");

  const signerCount = reader.byte();
  const readonlySigned = reader.byte();
  const readonlyUnsigned = reader.byte();
  const mask = reader.view(4).getUint32(0, true);
  reader.take(32);
  const instructionCount = reader.byte();
  const accountCount = reader.byte();
  if (
    (mask & ~KNOWN_MASK_BITS) !== 0 ||
    (mask & MASK_PRIORITY_FEE) === 1 ||
    (mask & MASK_PRIORITY_FEE) === 2
  ) {
    throw new Error("The message sets a config bit that the page does not know.");
  }

  if (
    signerCount === 0 ||
    signerCount + readonlyUnsigned > accountCount ||
    readonlySigned > signerCount
  ) {
    throw new Error("The message header contradicts its account count.");
  }

  const addresses = Array.from({ length: accountCount }, () => base58(reader.take(32)));
  const config: DecodedConfig = {
    priorityFee: (mask & MASK_PRIORITY_FEE) === 0 ? null : reader.view(8).getBigUint64(0, true),
    computeUnitLimit:
      (mask & MASK_COMPUTE_UNIT_LIMIT) === 0 ? null : reader.view(4).getUint32(0, true),
    loadedAccountsDataSizeLimit:
      (mask & MASK_LOADED_ACCOUNTS_DATA_SIZE) === 0 ? null : reader.view(4).getUint32(0, true),
    heapSize: (mask & MASK_HEAP_SIZE) === 0 ? null : reader.view(4).getUint32(0, true),
  };
  const headers = Array.from({ length: instructionCount }, () => {
    const program = reader.byte();
    const accountsLength = reader.byte();

    return { program, accountsLength, dataLength: reader.view(2).getUint16(0, true) };
  });
  const accounts = addresses.map((address, index): DecodedAccount => {
    const signer = index < signerCount;
    const readonlyFrom = signer ? signerCount - readonlySigned : accountCount - readonlyUnsigned;

    return { address, signer, writable: index < readonlyFrom };
  });
  const accountAt = (index: number): DecodedAccount => {
    const account = accounts[index];
    if (account === undefined)
      throw new Error("An instruction names an account that the message lacks.");

    return account;
  };
  const instructions = headers.map((header) => ({
    program: accountAt(header.program).address,
    accounts: Array.from(reader.take(header.accountsLength), accountAt),
    data: reader.take(header.dataLength),
  }));
  reader.finish();

  return { signerCount, config, accounts, instructions };
}
