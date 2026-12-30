// The rent that a landed cancel of a schedule gave back, from the bunker's SOL before the text and
// after the refresh. The bunker also paid the relay fee that the text states, so the refund is the
// change in SOL plus that fee.

import type { Holding } from "@intents/command/model/holdings";

import { relayFee } from "@/model/text-lines";
import { SOL_MINT } from "@/tokens";

const SOL_AMOUNT = /^(\d+)(?:\.(\d{1,9}))? SOL$/;

const lamportsOf = (holdings: readonly Holding[]): bigint | null => {
  const sol = holdings.find((holding) => holding.mint === SOL_MINT);

  return sol === undefined ? null : BigInt(sol.units);
};

/// The relay fee of `text` in lamports. A text with no fee, or a fee in another token, pays none in SOL.
function relayLamports(text: string): bigint {
  const [, whole = "", fraction = ""] = SOL_AMOUNT.exec(relayFee(text) ?? "") ?? [];

  return whole === "" ? 0n : BigInt(whole) * 1_000_000_000n + BigInt(fraction.padEnd(9, "0"));
}

/// The lamports that came back, or `null` while the refresh shows no gain yet.
export function cancelRefund(
  before: readonly Holding[],
  after: readonly Holding[],
  text: string
): bigint | null {
  const was = lamportsOf(before);
  const now = lamportsOf(after);
  if (was === null || now === null || now === was) return null;

  const refund = now - was + relayLamports(text);

  return refund > 0n ? refund : null;
}
