// The arguments of a registry `execute` with no step, in the layout of `execute_args.rs` in
// `intents-spec`. A relayed Vector cancel runs one, and its only effect is the relay fee.

import { ByteReader } from "#/bytes";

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

/// A borsh `Option` tag. A tag other than 0 or 1 is no layout.
function some(reader: ByteReader): boolean {
  const tag = reader.byte();
  if (tag > 1) throw new LayoutEnded();

  return tag === 1;
}

/// The arguments of `execute` instruction data with zero steps, or `null` for other data. The
/// guard entries and the label hints must have a valid layout, but the result does not hold them.
export function readFeeOnlyExecute(data: Uint8Array): FeeOnlyExecute | null {
  const reader = new ByteReader(data, () => new LayoutEnded());
  try {
    const discriminator = reader.take(EXECUTE_DISCRIMINATOR.length);
    if (!discriminator.every((byte, at) => byte === EXECUTE_DISCRIMINATOR[at])) return null;

    if (reader.u32() !== 0) return null;

    const expiresAt = reader.u64();
    const issuedAt = reader.u64();
    const principal = some(reader) ? reader.byte() : null;
    const relayFee = some(reader) ? reader.u64() : null;
    const guardCount = reader.u32();
    for (let guard = 0; guard < guardCount; guard++) {
      reader.byte();
      reader.take(reader.u32());
    }

    if (some(reader)) {
      reader.take(32);
      reader.take(reader.u32() * 2);
    }

    return reader.done ? { expiresAt, issuedAt, principal, relayFee } : null;
  } catch (error) {
    if (error instanceof LayoutEnded) return null;

    throw error;
  }
}
