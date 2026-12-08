// Little-endian integers and UTF-8 seeds, as Solana programs lay them out in instruction data,
// account data and program address seeds.

/// A byte array that WebCrypto and WebAuthn accept as input.
export type Bytes = Uint8Array<ArrayBuffer>;

export function utf8(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

export function dataView(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

export function u32le(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  dataView(bytes).setUint32(0, value, true);

  return bytes;
}

export function u64le(value: bigint): Uint8Array {
  const bytes = new Uint8Array(8);
  dataView(bytes).setBigUint64(0, value, true);

  return bytes;
}

export async function hash(bytes: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", Uint8Array.from(bytes)));
}
