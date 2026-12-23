// The lists of a command that go together by position, such as the addresses and the labels of
// "label bob, carol as Bob, Carol". The template's list slots form one such set. A list option whose
// default is one entry belongs to it, and takes that entry once for each value of the others.

import type { Action } from "#/model/actions";
import type { SlotStep } from "#/model/grammar";
import { roleOf } from "#/model/inputs";

type Values = Readonly<Record<string, string>>;

const countOf = (value: string) => value.split(",").filter((part) => part.trim() !== "").length;

function listSlots(action: Action): SlotStep[] {
  const lists = action.phrase.steps.flatMap((step) =>
    step.kind === "slot" && step.type.list ? [step] : []
  );
  return lists.length > 1 ? lists : [];
}

interface RepeatedOption {
  slot: SlotStep;
  entry: string;
}

function repeatedOptions(action: Action): RepeatedOption[] {
  return action.phrase.options.flatMap(({ slot }) => {
    const input = action.definition.inputs.find((one) => one.name === slot.key);
    const role = input === undefined ? null : roleOf(input);
    if (!slot.type.list || role?.kind !== "option" || !Array.isArray(role.fallback)) return [];

    const [entry, ...others] = role.fallback;
    return entry === undefined || others.length > 0 ? [] : [{ slot, entry: String(entry) }];
  });
}

/// The value of each repeated option when every list slot holds the same number of values above one.
export function repeatedValues(action: Action, values: Values): Values {
  const counts = new Set(listSlots(action).map((slot) => countOf(values[slot.key] ?? "")));
  const [count = 0] = counts;
  if (counts.size !== 1 || count < 2) return {};

  return Object.fromEntries(
    repeatedOptions(action).map(({ slot, entry }) => [
      slot.key,
      Array.from({ length: count }, () => entry).join(","),
    ])
  );
}

/// A problem of each list that holds another number of values than the first one. An empty list is
/// missing, not wrong.
export function parallelProblems(action: Action, values: Values): Record<string, string> {
  const [first, ...others] = listSlots(action);
  const count = first === undefined ? 0 : countOf(values[first.key] ?? "");
  if (first === undefined || count === 0) return {};

  const name = first.label.toLowerCase();
  const slots = [...others, ...repeatedOptions(action).map((option) => option.slot)];
  return Object.fromEntries(
    slots.flatMap((slot) => {
      const own = countOf(values[slot.key] ?? "");
      if (own === 0 || own === count) return [];

      return [[slot.key, `${own} given, and ${name} holds ${count}. Give one for each`]];
    })
  );
}
