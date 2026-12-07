// Base58 addresses: a check for a pasted one, and a short form for a label.

import { fromBase58 } from "@sdp/intents-client/encoding";

/// Whether `text` is base58 that decodes to 32 bytes.
export function isAddress(text: string): boolean {
  if (text.length < 32 || text.length > 44) return false;

  try {
    return fromBase58(text).length === 32;
  } catch {
    return false;
  }
}

export function short(address: string): string {
  return `${address.slice(0, 4)}…${address.slice(-4)}`;
}
