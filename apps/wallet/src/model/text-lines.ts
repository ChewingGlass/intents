// The relay's fee and the validity window of a Vector text, read from the lines that the text
// format writes (`crates/core/vector-text`). The page shows them beside the text, which states them.

const RELAY = /^Relay: (.+) to \S+$/m;
const RENT = /^Rent: up to (\d+(?:\.\d+)? SOL) from .+$/m;
const VALID = /^Valid: until ((?:\d{4}-\d{2}-\d{2} )?\d{2}:\d{2}:\d{2} UTC)$/m;

/// The fee that the vault pays the relay, such as `0.000005 SOL`, or null for a text with none.
export function relayFee(text: string): string | null {
  return RELAY.exec(text)?.[1] ?? null;
}

export function rentCap(text: string): string | null {
  return RENT.exec(text)?.[1] ?? null;
}

/// The end of the window that the text states, such as `19:45:42 UTC`, or null for a text with none.
export function validUntil(text: string): string | null {
  return VALID.exec(text)?.[1] ?? null;
}
