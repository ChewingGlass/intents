// The unit of an amount that a quote reports in base units only. Its decimals turn the base units
// into the decimal that the command takes. A mint has them, or the command states them.

import type { AmountDisplay, InterfaceDefinition } from "@intents/client/service";
import { type Input, referencedInput, referencedOutput, unitMintOutput } from "#/model/inputs";

/// What the command states, and what the read named `read` reports.
export interface KnownValues {
  read: string;
  inputs: Record<string, unknown>;
  outputs: Record<string, unknown>;
}

/// The mint of an amount: its mint's input, the output of this read that fills that input, or an
/// output that the quote reports, such as a stake pool's mint.
export function unitMint(
  input: Input,
  known: KnownValues,
  definition: InterfaceDefinition
): string | null {
  const unit = input.display?.amount;
  if (unit === undefined || !("mint" in unit)) return null;

  const filled = unitMintOutput(definition, input);
  if (filled !== null)
    return filled.read === known.read ? textOf(known.outputs[filled.output]) : null;

  const reference = referencedInput(unit.mint);
  const output = referencedOutput(unit.mint);
  if (reference !== null) return textOf(known.inputs[reference]);

  return output === null ? unit.mint : textOf(known.outputs[output]);
}

/// The decimals that a unit states itself, such as those of a coin that the command creates.
export function statedDecimals(
  unit: AmountDisplay,
  inputs: Readonly<Record<string, unknown>>
): number | null {
  if (!("decimals" in unit)) return null;

  const reference = typeof unit.decimals === "string" ? referencedInput(unit.decimals) : null;
  const value = reference === null ? unit.decimals : inputs[reference];
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 255
    ? value
    : null;
}

const textOf = (value: unknown) => (typeof value === "string" ? value : null);
