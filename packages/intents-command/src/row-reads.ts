// A read per row of the next slot that takes a pick, when an offered read takes that row and
// reports a value that the command already holds. A deposit's vault rows read `vault.position`,
// whose `asset` must be the asset typed. The read's inputs, its output and the command's input meet
// by name only. Its answers join the probe cache.

import type { BatchedRead, InterfaceDefinition } from "@sdp/intents-client/service";

import { choicesFor, knownMints, resolvedValue, type SlotContext } from "./choices";
import type { CommandContext } from "./context";
import { caretRange } from "./model/actions";
import { short } from "./model/addresses";
import type { SlotStep } from "./model/grammar";
import type { Parsed } from "./parse";
import { probeKey, rankedSlot } from "./probes";

export interface RowRead {
  key: string;
  read: BatchedRead;
  /// The read's input that takes the row, and the row's value.
  row: string;
  value: string;
  /// The output that must equal `expected`, the command's own value of the same name.
  output: string;
  expected: string;
}

interface Reader {
  definition: InterfaceDefinition;
  row: string;
  output: string;
}

/// The offered read that takes a row of `step` and reports an input that the command holds.
function readerOf(parsed: Parsed, context: CommandContext, step: SlotStep): Reader | null {
  const { action } = parsed;
  if (action === null || step.type.labelKind === null) return null;

  const names = new Set(action.definition.inputs.map((input) => input.name));
  const typed = (name: string) => (parsed.values[name] ?? "") !== "";
  const readers = [...context.offered.definitions.values()].flatMap((definition): Reader[] => {
    if (definition.read !== true) return [];

    const rows = definition.inputs.filter((input) => input.labelKind === step.type.labelKind);
    const [row] = rows;
    const bound = definition.inputs.every((input) => input === row || names.has(input.name));
    const output = definition.outputs.find((one) => one.name !== step.key && typed(one.name));
    return row !== undefined && rows.length === 1 && bound && output !== undefined
      ? [{ definition, row: row.name, output: output.name }]
      : [];
  });

  return readers.length === 1 ? (readers[0] ?? null) : null;
}

/// The value of an input of the command, as the read takes it: the acting address for a signer, or
/// the typed value resolved.
function inputValue(parsed: Parsed, slot: SlotContext, name: string): string {
  const input = parsed.action?.definition.inputs.find((one) => one.name === name);
  if (input?.signer === true) return parsed.acting.address;

  const steps = parsed.action?.phrase.steps ?? [];
  const step = steps.find((one) => one.kind === "slot" && one.key === name);
  const typed = parsed.values[name] ?? "";
  return step?.kind === "slot" ? resolvedValue(choicesFor(step, slot), typed) : typed;
}

export function wantedRowReads(parsed: Parsed, context: CommandContext): RowRead[] {
  const { action } = parsed;
  const step = rankedSlot(parsed, context);
  const reader = step === null ? null : readerOf(parsed, context, step);
  if (action === null || step === null || reader === null) return [];

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const { definition } = reader;
  const expected = inputValue(parsed, slot, reader.output);
  return choicesFor(step, slot).map((choice) => {
    const inputs = Object.fromEntries(
      definition.inputs.map((input) => [
        input.name,
        input.name === reader.row ? choice.value : inputValue(parsed, slot, input.name),
      ])
    );
    const read = { interface: caretRange(definition.id, definition.version), inputs };
    const key = `read ${probeKey(parsed)} ${JSON.stringify(read)}`;
    return { key, read, row: reader.row, value: choice.value, output: reader.output, expected };
  });
}

/// Why a row cannot work, from its read, such as a vault that takes another asset, or null.
export function rowReadRefusal(
  parsed: Parsed,
  context: CommandContext,
  step: SlotStep,
  choice: string
): string | null {
  const { action } = parsed;
  if (action === null) return null;

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const value = resolvedValue(choicesFor(step, slot), choice);
  const wanted = wantedRowReads(parsed, context).find((one) => one.value === value);
  const result = wanted === undefined ? undefined : context.probes.get(wanted.key);
  if (result?.kind !== "refused") return null;

  return result.refusals[0]?.message ?? null;
}

/// The words of a refused row: the value that its read reported, by its label where one is known.
export function reportedText(context: SlotContext, output: string, value: string): string {
  const name = knownMints(context, "mint").find((choice) => choice.value === value)?.label;
  const typed = context.values[output] ?? "";
  return `takes ${name ?? short(value)}, not ${typed}`;
}
