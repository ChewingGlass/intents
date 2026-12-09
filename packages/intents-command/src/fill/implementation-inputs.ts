// An implementation's own inputs (`DESIGN.md`, 4.21; spec 1.14), such as Orca's pool. A command
// names no implementation, so each one fills its own: the value that the person types, else the
// output of the read that the input names. These values are untrusted. The implementation's message
// prints each one, and the postconditions bound the result.

import {
  type BatchedRead,
  type BoundValue,
  boundImplementation,
  type ImplementationDefinition,
  type ReadBinding,
} from "@sdp/intents-client/service";
import type { SlotContext } from "#/choices";
import { caretRange } from "#/model/actions";
import { slotStep } from "#/model/grammar";
import { referencedInput } from "#/model/inputs";
import { type Offered, withoutVersion } from "#/model/offered";
import { slotTypeOf } from "#/model/slot-type";
import type { CommandService } from "./service";
import { typedValue } from "./values";

type Inputs = Record<string, unknown>;

export type OwnDocument = Pick<ImplementationDefinition, "reads" | "inputs">;

const FROM = /^\{reads\.(\w+)\.outputs\.(\w+)\}$/;

/// Whether the offered implementation declares own inputs, so its document is worth reading.
export function hasOwnInputs(offered: Offered, interfaceId: string, implementation: string) {
  const listed = offered.implementations.get(interfaceId) ?? [];
  return listed.some((entry) => entry.id === implementation && (entry.inputs ?? []).length > 0);
}

/// The value of each own input that the command or a read gives. `inputs` are the interface's
/// inputs in base units. A read that fails leaves its input absent.
export async function ownInputsOf(
  document: OwnDocument,
  inputs: Inputs,
  slot: SlotContext,
  service: CommandService
): Promise<Inputs> {
  const entries = await Promise.all(
    (document.inputs ?? []).map(async (input): Promise<[string, unknown] | null> => {
      const typed = slot.values[input.name] ?? "";
      const type = slotTypeOf(input);
      if (typed !== "" && type !== null)
        return [input.name, typedValue(slotStep(input.name, input.name, type), typed, slot)];

      const value = await fromRead(document, input.from, inputs, slot, service);
      return value === undefined ? null : [input.name, value];
    })
  );

  return Object.fromEntries(entries.filter((entry) => entry !== null));
}

async function fromRead(
  document: OwnDocument,
  from: string | undefined,
  inputs: Inputs,
  slot: SlotContext,
  service: CommandService
): Promise<unknown> {
  const [, read, output] = FROM.exec(from ?? "") ?? [];
  const binding = read === undefined ? undefined : document.reads?.[read];
  if (output === undefined || binding === undefined || typeof binding === "string")
    return undefined;

  const body = readBody(binding, inputs, slot.context.offered);
  if (body === null) return undefined;

  const answer = await service.read(body).catch(() => null);
  const value = answer?.outputs[output];
  return value ?? undefined;
}

/// An own read names only its implementation, so its interface is the one that offers it.
function readBody(binding: ReadBinding, inputs: Inputs, offered: Offered): BatchedRead | null {
  const id = withoutVersion(binding.implementation);
  const [interfaceId] =
    [...offered.implementations].find(([, listed]) => listed.some((entry) => entry.id === id)) ??
    [];
  const definition = interfaceId === undefined ? undefined : offered.definitions.get(interfaceId);
  if (definition === undefined) return null;

  return {
    interface: caretRange(definition.id, definition.version),
    implementation: binding.implementation,
    inputs: boundInputs(binding, inputs),
  };
}

/// The inputs that a binding states, each from the named input or as its literal.
export function boundInputs(binding: string | ReadBinding | undefined, inputs: Inputs): Inputs {
  if (binding === undefined || typeof binding === "string") return {};

  const value = (bound: BoundValue) => {
    const name = typeof bound === "string" ? referencedInput(bound) : null;
    return name === null ? bound : inputs[name];
  };
  return Object.fromEntries(
    Object.entries(binding.inputs).map(([key, bound]) => [key, value(bound)])
  );
}

/// The implementation that a binding names, in either form.
export const bindingImplementation = (binding: string | ReadBinding | undefined) =>
  binding === undefined ? undefined : boundImplementation(binding);
