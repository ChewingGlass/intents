// Little-endian integers and UTF-8 seeds, as Solana programs lay them out in instruction data,
// account data and program address seeds.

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

export function readU64(bytes: Uint8Array, offset: number): bigint {
  return dataView(bytes).getBigUint64(offset, true);
}

export function readU128(bytes: Uint8Array, offset: number): bigint {
  return readU64(bytes, offset) | (readU64(bytes, offset + 8) << 64n);
}
