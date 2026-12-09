// What a command sends from its acting address, by the amounts that its outflows bound. A proposal
// sends nothing itself, so its nested command says what the multisig's vault sends when it runs.

import { amountHolding, type SlotContext } from "./choices";
import type { CommandContext } from "./context";
import { spendsAmount } from "./outflows";
import type { Parsed } from "./parse";
import { baseUnits } from "./problems";

/// The base units of `mint` that the command sends. `all` sends the whole holding. An amount that
/// is not a number sends nothing, because the box already reports it as a problem.
export function sentUnits(parsed: Parsed, context: CommandContext, mint: string): bigint {
  const { action } = parsed;
  if (action === null) return 0n;

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const amounts = action.phrase.steps.flatMap((step) =>
    step.kind === "slot" && step.type.kind === "amount" && spendsAmount(action, step.key)
      ? [step]
      : []
  );

  return amounts
    .map((step) => {
      const held = amountHolding(step, slot);
      const typed = parsed.values[step.key] ?? "";
      if (held?.mint !== mint) return 0n;
      if (typed.toLowerCase() === "all") return BigInt(held.units);

      return baseUnits(typed, held.decimals) ?? 0n;
    })
    .reduce((sum, units) => sum + units, 0n);
}

/// The nested command that a multisig's vault signs, such as the transaction of a proposal.
export function vaultCommand(parsed: Parsed): Parsed | null {
  const { acting } = parsed;
  if (acting.multisig !== undefined && acting.address === acting.multisig.vault) return parsed;

  return parsed.nested === null ? null : vaultCommand(parsed.nested.parsed);
}
