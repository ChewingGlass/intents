// Little-endian integers, byte concatenation and a bounded cursor, which the review modules build
// and read instruction data and messages with.

export function u16le(value: number): Uint8Array {
  const bytes = new Uint8Array(2);
  new DataView(bytes.buffer).setUint16(0, value, true);

  return bytes;
}

export function u32le(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  new DataView(bytes.buffer).setUint32(0, value, true);

  return bytes;
}

export function u64le(value: bigint): Uint8Array {
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, value, true);

  return bytes;
}

export function concat(parts: readonly Uint8Array[]): Uint8Array {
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

/// A cursor over bytes. A read past the end throws `ended()`, and each read is a copy.
export class ByteReader {
  #at = 0;
  readonly #bytes: Uint8Array;
  readonly #ended: () => Error;

  constructor(bytes: Uint8Array, ended: () => Error) {
    this.#bytes = bytes;
    this.#ended = ended;
  }

  take(length: number): Uint8Array {
    const next = this.#at + length;
    if (next > this.#bytes.length) throw this.#ended();

    const taken = this.#bytes.slice(this.#at, next);
    this.#at = next;

    return taken;
  }

  byte(): number {
    return this.take(1)[0] ?? 0;
  }

  u16(): number {
    return this.#view(2).getUint16(0, true);
  }

  u32(): number {
    return this.#view(4).getUint32(0, true);
  }

  u64(): bigint {
    return this.#view(8).getBigUint64(0, true);
  }

  get done(): boolean {
    return this.#at === this.#bytes.length;
  }

  #view(length: number): DataView {
    return new DataView(this.take(length).buffer);
  }
}
