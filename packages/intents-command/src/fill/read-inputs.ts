// The inputs of an interface's read, as the command and the read interface fill them.

import type { InterfaceDefinition, InterfaceRead } from "@sdp/intents-client/service";
import type { SlotContext } from "#/choices";
import { slotStep } from "#/model/grammar";
import { referencedInput } from "#/model/inputs";
import { slotTypeOf } from "#/model/slot-type";
import { literalValue, typedValue } from "./values";

type Inputs = Record<string, unknown>;

/// The read's inputs: those the interface binds, then each unbound one from the command's option
/// or the read interface's default.
export function readInputsOf(
  read: InterfaceRead,
  definition: InterfaceDefinition,
  inputs: Inputs,
  slot: SlotContext
): Inputs {
  const entries = definition.inputs.map((input): [string, unknown] => {
    const bound = read.inputs[input.name];
    const type = slotTypeOf(input);
    if (bound !== undefined) {
      const other = typeof bound === "string" ? referencedInput(bound) : null;
      return [input.name, other === null || type === null ? bound : inputs[other]];
    }

    const typed = slot.values[`${read.name}.${input.name}`];
    if (typed !== undefined && type !== null)
      return [input.name, typedValue(slotStep(input.name, input.name, type), typed, slot)];

    return [
      input.name,
      input.default === undefined || type === null ? null : literalValue(type, input.default),
    ];
  });

  return Object.fromEntries(entries);
}
