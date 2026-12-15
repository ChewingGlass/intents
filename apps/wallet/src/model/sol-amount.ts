import { parseDecimal } from "@intents/client/decimal";

const LAMPORTS_PER_SOL = 1_000_000_000n;

/// The lamports of a decimal amount of SOL with up to nine decimals, or `null` for empty text, other
/// text and zero.
export function lamportsOf(sol: string): string | null {
  const parsed = parseDecimal(sol);
  if (parsed.kind !== "valid" || parsed.fraction.length > 9) return null;

  const total = BigInt(parsed.whole) * LAMPORTS_PER_SOL + BigInt(parsed.fraction.padEnd(9, "0"));

  return total === 0n ? null : total.toString();
}
