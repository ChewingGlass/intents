// A command written again from its values, with the caret at one slot, so a click on a slot's chip
// fills that slot next. The words keep the template's order. A filler word stays when a value or
// the caret follows it.

import type { Step } from "@/model/grammar";
import type { Parsed, Placement } from "./parse";
import { quoted } from "./words";

/// A word of the written command, or the place of the caret, before the slot's value if it has one.
type Part = { kind: "word"; text: string } | { kind: "caret"; filled: boolean };

/// The template's words, with each value, the caret at `key`, and no filler word before an empty slot.
function templateParts(
  steps: Step[],
  values: Readonly<Record<string, string>>,
  key: string
): Part[] {
  const kept = steps.map((step) =>
    step.kind === "word" ? null : step.key === key || (values[step.key] ?? "") !== ""
  );

  return steps.flatMap((step, index): Part[] => {
    if (step.kind === "word") {
      const next = kept.slice(index).find((keep) => keep !== null);
      return next === true ? [{ kind: "word", text: step.words[0] ?? "" }] : [];
    }

    const value = values[step.key] ?? "";
    const caret: Part[] = step.key === key ? [{ kind: "caret", filled: value !== "" }] : [];
    return [...caret, ...(value === "" ? [] : [{ kind: "word" as const, text: quoted(value) }])];
  });
}

/// The options that the command sets, each with its value, or `none` for an empty one.
function optionParts(parsed: Parsed, key: string): Part[] {
  return (parsed.action?.phrase.options ?? []).flatMap((option): Part[] => {
    const value = parsed.values[option.slot.key];
    if (value === undefined) return [];

    const words = option.words.map((text): Part => ({ kind: "word", text }));
    const caret: Part[] = option.slot.key === key ? [{ kind: "caret", filled: true }] : [];
    return [...words, ...caret, { kind: "word", text: value === "" ? "none" : quoted(value) }];
  });
}

/// The command with the caret at the slot `key`: before its value, or in an empty word where it goes.
/// Null for a command whose slot holds a nested command, which this does not write.
export function slotPlacement(parsed: Parsed, key: string): Placement | null {
  const { action } = parsed;
  if (action === null || parsed.nested !== null) return null;

  const parts = [
    { kind: "word" as const, text: action.phrase.verb },
    ...templateParts(action.phrase.steps, parsed.values, key),
    ...optionParts(parsed, key),
  ];
  const at = parts.findIndex((part) => part.kind === "caret");
  const caret = parts[at];
  if (caret?.kind !== "caret") return null;

  const words = (from: Part[]) => from.flatMap((part) => (part.kind === "word" ? [part.text] : []));
  const before = `${words(parts.slice(0, at)).join(" ")} `;
  const after = words(parts.slice(at + 1)).join(" ");
  // An empty slot gets a word of its own between two spaces, so typing there starts a new word.
  const text = caret.filled || after === "" ? before + after : `${before} ${after}`;

  return { text, caret: before.length, slot: key };
}
