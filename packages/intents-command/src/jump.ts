// A command written again from its values, in the template's order and with the words a person
// types, with the caret at one slot. A click on a slot's chip or on a row writes the command this
// way, so the order of the clicks never shows in the text. A filler word stays when a value or the
// caret follows it.

import { type Action, spokenVerb } from "#/model/actions";
import type { OptionStep, SlotStep, Step } from "#/model/grammar";
import type { Offered } from "#/model/offered";
import { choicesFor, type SlotContext } from "./choices";
import { type CommandContext, topActing } from "./context";
import { repeatedValues } from "./parallel-lists";
import { optionAt, type Parsed, type Placement, parse, typedKey } from "./parse";
import { quoted, wordsOf } from "./words";

/// Where the caret sits in its slot: before the value, in the empty word where the value goes, or
/// after the last value of a list.
type CaretSpot = "beforeValue" | "emptySlot" | "afterValue";

/// A word of the written command, or the place of the caret.
type Part = { kind: "word"; text: string } | { kind: "caret"; spot: CaretSpot };

type ValueWord = (step: SlotStep, value: string) => string;

/// Where the caret goes: a slot by its key, after the values of a list slot, after the option words
/// that end the command, or the end.
type CaretAt =
  | { kind: "slot"; key: string }
  | { kind: "listEnd"; key: string }
  | { kind: "option"; option: OptionStep }
  | null;

const caretKey = (at: CaretAt) => (at?.kind === "slot" || at?.kind === "listEnd" ? at.key : null);

/// The value of the slot `key`, with the caret when `at` names the slot.
function slotParts(key: string, value: Part[], at: CaretAt): Part[] {
  if (caretKey(at) !== key) return value;
  if (at?.kind === "listEnd") return [...value, { kind: "caret", spot: "afterValue" }];

  return [{ kind: "caret", spot: value.length === 0 ? "emptySlot" : "beforeValue" }, ...value];
}

/// The template's words, with each value, the caret at `at`, and no filler word before an empty slot.
function templateParts(
  steps: Step[],
  values: Parsed["values"],
  at: CaretAt,
  word: ValueWord
): Part[] {
  const key = caretKey(at);
  const kept = steps.map((step) =>
    step.kind === "word" ? null : step.key === key || (values[step.key] ?? "") !== ""
  );

  return steps.flatMap((step, index): Part[] => {
    if (step.kind === "word") {
      const next = kept.slice(index).find((keep) => keep !== null);
      return next === true ? [{ kind: "word", text: step.words[0] ?? "" }] : [];
    }

    const value = values[step.key] ?? "";
    const written: Part[] = value === "" ? [] : [{ kind: "word", text: word(step, value) }];
    return slotParts(step.key, written, at);
  });
}

/// The options that the command sets, each with its value or `none`, then the open option. The parse
/// fills a repeated option again, so its words stay out.
function optionParts(parsed: Parsed, at: CaretAt, word: ValueWord): Part[] {
  const phrase = (option: OptionStep) => option.words.map((text): Part => ({ kind: "word", text }));
  const repeated = parsed.action === null ? {} : repeatedValues(parsed.action, parsed.values);
  const set = (parsed.action?.phrase.options ?? []).flatMap((option): Part[] => {
    const value = parsed.values[option.slot.key];
    if (value === undefined || value === repeated[option.slot.key]) return [];

    const text = value === "" ? "none" : word(option.slot, value);
    return [...phrase(option), ...slotParts(option.slot.key, [{ kind: "word", text }], at)];
  });
  const opened: Part[] =
    at?.kind === "option" ? [...phrase(at.option), { kind: "caret", spot: "emptySlot" }] : [];

  return [...set, ...opened];
}

function written(
  parsed: Parsed,
  action: Action,
  at: CaretAt,
  word: ValueWord,
  offered: Offered
): Placement {
  const key = caretKey(at);
  const parts = [
    { kind: "word" as const, text: spokenVerb(action, offered, parsed.acting.scope) },
    ...templateParts(action.phrase.steps, parsed.values, at, word),
    ...optionParts(parsed, at, word),
  ];
  const words = (from: Part[]) => from.flatMap((part) => (part.kind === "word" ? [part.text] : []));
  const index = parts.findIndex((part) => part.kind === "caret");
  const caret = parts[index];
  if (caret?.kind !== "caret") {
    const text = words(parts).join(" ");
    return { text, caret: text.length };
  }

  const slot = key === null ? {} : { slot: key };
  const lead = words(parts.slice(0, index)).join(" ");
  const after = words(parts.slice(index + 1)).join(" ");
  if (caret.spot === "afterValue")
    return { text: after === "" ? lead : `${lead} ${after}`, caret: lead.length, ...slot };

  const before = `${lead} `;
  // An empty slot gets a word of its own between two spaces, so typing there starts a new word.
  const text = caret.spot === "beforeValue" || after === "" ? before + after : `${before} ${after}`;
  return { text, caret: before.length, ...slot };
}

/// A list's values each written by `one`, separated by commas, or a value of any other slot.
function eachValue(step: SlotStep, value: string, one: (part: string) => string): string {
  if (!step.type.list) return one(value);

  const parts = value.split(",").map((part) => part.trim());
  return parts
    .filter((part) => part !== "")
    .map(one)
    .join(", ");
}

/// Each choice as its whole name, and any other value as the command holds it.
function typedWords(slot: SlotContext): ValueWord {
  return (step, value) => {
    const choices = choicesFor(step, slot);
    const typedOne = (one: string) =>
      (choices.some((choice) => choice.key === one) ? typedKey(one, choices) : null) ?? quoted(one);
    return eachValue(step, value, typedOne);
  };
}

const sameValues = (one: Parsed["values"], other: Parsed["values"]) =>
  Object.keys(one).length === Object.keys(other).length &&
  Object.entries(one).every(([key, value]) => other[key] === value);

/// The command in typed words, or with each value whole when the typed words read back as other
/// values. Null for a command whose slot holds a nested command, which this does not write.
function placement(parsed: Parsed, context: CommandContext, at: CaretAt): Placement | null {
  const { action } = parsed;
  if (action === null || parsed.nested !== null) return null;

  const slot = { context, action, values: parsed.values, acting: parsed.acting };
  const typed = written(parsed, action, at, typedWords(slot), context.offered);
  const kept = sameValues(parse(wordsOf(typed.text), context).values, parsed.values);
  return kept
    ? typed
    : written(parsed, action, at, (step, value) => eachValue(step, value, quoted), context.offered);
}

/// The command with the caret at the slot `key`: before its value, or in an empty word where it goes.
export function slotPlacement(
  parsed: Parsed,
  key: string,
  context: CommandContext
): Placement | null {
  return placement(parsed, context, { kind: "slot", key });
}

/// The command with the option `key` opened after it, and the caret where its value goes.
export function optionPlacement(
  parsed: Parsed,
  key: string,
  context: CommandContext
): Placement | null {
  const option = parsed.action?.phrase.options.find((entry) => entry.slot.key === key);
  return option === undefined ? null : placement(parsed, context, { kind: "option", option });
}

/// The first empty slot after `filled`, or else the first empty slot from the start.
function nextEmpty(steps: Step[], values: Parsed["values"], filled: string | null): string | null {
  const slots = steps.flatMap((step) => (step.kind === "slot" ? [step] : []));
  const from = slots.findIndex((step) => step.key === filled) + 1;
  const ordered = [...slots.slice(from), ...slots.slice(0, from)];
  return ordered.find((step) => (values[step.key] ?? "") === "")?.key ?? null;
}

/// The command of `action` with `values`, written in typed words, with the caret at the next empty
/// slot after `filled`, or else at the end.
export function valuesPlacement(
  action: Action,
  values: Parsed["values"],
  filled: string,
  context: CommandContext
): Placement | null {
  const acting = topActing(context);
  const parsed: Parsed = { action, values, nested: null, acting, roles: [], next: 0 };
  const key = nextEmpty(action.phrase.steps, values, filled);
  return placement(parsed, context, key === null ? null : { kind: "slot", key });
}

/// `key` when it names a list slot of the command that holds a value.
function filledList(parsed: Parsed, key: string | null): string | null {
  const { steps, options } = parsed.action?.phrase ?? { steps: [], options: [] };
  const slots = [
    ...steps.flatMap((step) => (step.kind === "slot" ? [step] : [])),
    ...options.map((option) => option.slot),
  ];
  const list = slots.find((slot) => slot.key === key && slot.type.list);
  return list === undefined || (parsed.values[list.key] ?? "") === "" ? null : list.key;
}

/// The command after a click on a row wrote `text`. The caret stays after the values of a list
/// slot that `filled` names, so a comma can add the next value. Else it goes after the option words
/// that end the command, or to the next empty slot after `filled`, or to the end. `spaced` ends a
/// command whose caret is at the end with a space, so the list offers the options.
export function acceptedPlacement(
  text: string,
  filled: string | null,
  spaced: boolean,
  context: CommandContext
): Placement | null {
  const words = wordsOf(text);
  const parsed = parse(words, context);
  const open = parsed.action?.phrase.options.find(
    (option) => optionAt([option], words, words.length - option.words.length) !== undefined
  );
  const list = filledList(parsed, filled);
  const key = nextEmpty(parsed.action?.phrase.steps ?? [], parsed.values, filled);
  const at: CaretAt =
    list !== null
      ? { kind: "listEnd", key: list }
      : open !== undefined
        ? { kind: "option", option: open }
        : key === null
          ? null
          : { kind: "slot", key };
  const placed = placement(parsed, context, at);
  if (placed === null || at !== null || !spaced) return placed;

  return { text: `${placed.text} `, caret: placed.text.length + 1 };
}
