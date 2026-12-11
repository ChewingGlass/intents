// The provenance lines under the box: for each bound that the person states, who quoted it, so a
// suggestion that the person accepted still says where it came from.

import type { CommandContext } from "./context";
import type { Parsed } from "./parse";
import { quotedOptions, quotedTransaction, quoteFor, quoteKey, quoteLabel } from "./quotes";

/// Such as "min out 0.1012: quoted by orca whirlpools, pool Orca SOL/USDC (75cF…HwpE), 1% slippage".
/// A bound that the person typed apart from the quote says so, and names the quote.
export function quoteLines(parsed: Parsed, context: CommandContext): string[] {
  const { action, values, acting } = quotedTransaction(parsed);
  if (action === null) return [];

  const command = quoteKey(action, values, acting.address);
  return quotedOptions(action).flatMap((option) => {
    const quote = quoteFor(context.quotes, option.slot.key, command);
    const typed = values[option.slot.key] ?? "";
    const words = option.words.join(" ");
    if (quote?.kind !== "quoted" || typed === "") return [];

    return typed === quote.text
      ? [`${words} ${typed}: ${quote.source}`]
      : [`${words} ${typed}: typed. The quote is ${quoteLabel(quote)}, ${quote.source}`];
  });
}
