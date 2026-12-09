// The lookups of a command: the reads that fill an input that the person could pick, such as a
// withdrawal's asset, which the vault fixes (`DESIGN.md`, 4.21). The wallet reads them once the
// inputs that they bind hold values. A lookup belongs to the values that it was read for.

import type { InterfaceRead } from "@sdp/intents-client/service";

import type { SlotContext } from "#/choices";
import type { Action } from "#/model/actions";
import { referencedInput, referencedOutput, roleOf } from "#/model/inputs";

/// The outputs of each lookup read, by the read's name, in base units.
export type LookupOutputs = ReadonlyMap<string, Readonly<Record<string, unknown>>>;

export type LookupState =
  | { kind: "found"; outputs: LookupOutputs }
  | { kind: "failed"; message: string };

/// `command` is the `lookupKey` of the values that the lookups were read for.
export interface Lookups {
  command: string;
  state: LookupState;
}

export const NO_LOOKUPS: Lookups = { command: "", state: { kind: "found", outputs: new Map() } };

export function lookupReads(action: Action): InterfaceRead[] {
  const names = new Set(
    action.definition.inputs.flatMap((input) => {
      const role = roleOf(input);
      return role.kind === "lookup" ? [role.read] : [];
    })
  );
  return (action.definition.reads ?? []).filter((read) => names.has(read.name));
}

/// The inputs that the lookup reads bind, such as a withdrawal's vault.
export function lookupBoundInputs(action: Action): string[] {
  const bound = lookupReads(action).flatMap((read) =>
    Object.values(read.inputs).flatMap((value) => {
      const input = typeof value === "string" ? referencedInput(value) : null;
      return input === null ? [] : [input];
    })
  );

  return [...new Set(bound)];
}

/// The bound inputs that the person types, and that the command does not hold yet.
export function unboundLookupInputs(action: Action, values: Readonly<Record<string, string>>) {
  const typed = new Set([
    ...action.phrase.steps.flatMap((step) => (step.kind === "slot" ? [step.key] : [])),
    ...action.phrase.options.map((option) => option.slot.key),
  ]);
  return lookupBoundInputs(action).filter((key) => typed.has(key) && (values[key] ?? "") === "");
}

export function lookupKey(
  action: Action | null,
  values: Readonly<Record<string, string>>,
  acting: string
): string {
  if (action === null) return "";

  const bound = lookupBoundInputs(action).map((key) => [key, values[key] ?? ""]);
  return JSON.stringify([action.id, Object.fromEntries(bound), acting]);
}

/// The lookups of the command as it stands. Lookups of other values are still loading.
export function lookupFor(slot: SlotContext): LookupState | { kind: "loading" } {
  const { lookups } = slot.context;
  const command = lookupKey(slot.action, slot.values, slot.acting.address);
  return lookups.command === command ? lookups.state : { kind: "loading" };
}

const isText = (value: unknown): value is string => typeof value === "string";

/// An interface output that a lookup read reports under the same name, such as a vault's `shareMint`.
export function lookedUpOutput(outputs: LookupOutputs, reference: string): string | undefined {
  const output = referencedOutput(reference);
  if (output === null) return undefined;

  return [...outputs.values()].map((read) => read[output]).find(isText);
}

/// What a lookup found for a reference: a lookup input's output, or an interface output.
export function lookedUp(slot: SlotContext, reference: string): string | undefined {
  const state = lookupFor(slot);
  if (state.kind !== "found") return undefined;

  const name = referencedInput(reference);
  const input = slot.action.definition.inputs.find((entry) => entry.name === name);
  const role = input === undefined ? null : roleOf(input);
  if (role?.kind !== "lookup") return lookedUpOutput(state.outputs, reference);

  const value = state.outputs.get(role.read)?.[role.output];
  return isText(value) ? value : undefined;
}
