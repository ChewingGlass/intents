// The arguments of a registry `execute` with no step, in the layout of `execute_args.rs` in
// `intents-spec`. A relayed Vector cancel runs one, and its only effect is the relay fee.

/// `EXECUTE` in `intents-spec` (`registry/seeds.rs`).
export const EXECUTE_DISCRIMINATOR = Uint8Array.from([130, 221, 242, 154, 13, 193, 189, 29]);

export interface FeeOnlyExecute {
  expiresAt: bigint;
  issuedAt: bigint;
  /// The position of the principal in the remaining accounts of `execute`, or `null` for none.
  principal: number | null;
  relayFee: bigint | null;
}

class LayoutEnded extends Error {}

/// A cursor over instruction data. Every read checks the bound.
class ByteReader {
  #at = 0;
  readonly #bytes: Uint8Array;

  constructor(bytes: Uint8Array) {
    this.#bytes = bytes;
  }

  take(length: number): Uint8Array {
    const next = this.#at + length;
    if (next > this.#bytes.length) throw new LayoutEnded();

    const taken = this.#bytes.subarray(this.#at, next);
    this.#at = next;

    return taken;
  }

  byte(): number {
    return this.take(1)[0] ?? 0;
  }

  u32(): number {
    const taken = this.take(4);

    return new DataView(taken.buffer, taken.byteOffset, 4).getUint32(0, true);
  }

  u64(): bigint {
    const taken = this.take(8);

    return new DataView(taken.buffer, taken.byteOffset, 8).getBigUint64(0, true);
  }

  /// A borsh `Option` tag. A tag other than 0 or 1 is no layout.
  some(): boolean {
    const tag = this.byte();
    if (tag > 1) throw new LayoutEnded();

    return tag === 1;
  }

  get done(): boolean {
    return this.#at === this.#bytes.length;
  }
}

/// The arguments of `execute` instruction data with zero steps, or `null` for other data. The
/// guard entries and the label hints must have a valid layout, but the result does not hold them.
export function readFeeOnlyExecute(data: Uint8Array): FeeOnlyExecute | null {
  const reader = new ByteReader(data);
  try {
    const discriminator = reader.take(EXECUTE_DISCRIMINATOR.length);
    if (!discriminator.every((byte, at) => byte === EXECUTE_DISCRIMINATOR[at])) return null;

    if (reader.u32() !== 0) return null;

    const expiresAt = reader.u64();
    const issuedAt = reader.u64();
    const principal = reader.some() ? reader.byte() : null;
    const relayFee = reader.some() ? reader.u64() : null;
    const guardCount = reader.u32();
    for (let guard = 0; guard < guardCount; guard++) {
      reader.byte();
      reader.take(reader.u32());
    }

    if (reader.some()) {
      reader.take(32);
      reader.take(reader.u32() * 2);
    }

    return reader.done ? { expiresAt, issuedAt, principal, relayFee } : null;
  } catch (error) {
    if (error instanceof LayoutEnded) return null;

    throw error;
  }
}
