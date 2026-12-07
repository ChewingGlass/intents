// The highlighted row of the list under the bar, and what Enter does with it. The first row is
// highlighted until an arrow key or the mouse moves the highlight. Enter accepts the highlighted row
// unless the command is planned or planning and the person asked the list for nothing. Then a ready
// command signs, and a command that is still planning waits.

import type { Hint, Suggestion } from "./suggest";

export type Highlight = { kind: "first" } | { kind: "moved"; index: number };

export const FIRST: Highlight = { kind: "first" };

/// The index of the highlighted row in a list of `count` rows, or -1 for an empty list.
export function highlightedIndex(highlight: Highlight, count: number): number {
  if (count === 0) return -1;

  return highlight.kind === "first" ? 0 : Math.min(highlight.index, count - 1);
}

/// The highlight one row up or down. It wraps at both ends of the list.
export function steppedHighlight(highlight: Highlight, count: number, step: 1 | -1): Highlight {
  if (count === 0) return highlight;

  return { kind: "moved", index: (highlightedIndex(highlight, count) + step + count) % count };
}

/// The kinds of the preview under the bar, from the incomplete command to the planned one.
export type PreviewKind = "incomplete" | "planning" | "problem" | "failed" | "ready";

export interface EnterState {
  text: string;
  caret: number;
  hint: Hint;
  highlight: Highlight;
  /** Whether the list is on the page. Enter never accepts a row that the person cannot see. */
  listShown: boolean;
  preview: PreviewKind;
}

export type EnterResult =
  | { kind: "insert"; insert: string }
  | { kind: "sign" }
  | { kind: "nothing" };

/// Whether a listed value is longer than the caret word and starts with it.
function completesCaretWord(items: Suggestion[], typed: string): boolean {
  const lower = typed.toLowerCase();
  return (
    lower !== "" &&
    items.some(
      (item) => item.word.length > lower.length && item.word.toLowerCase().startsWith(lower)
    )
  );
}

/// The row that Enter or Tab accepts, if the list shows one.
export function highlightedRow(state: Pick<EnterState, "hint" | "highlight" | "listShown">) {
  const items = state.listShown ? state.hint.items : [];
  return items[highlightedIndex(state.highlight, items.length)];
}

/// What Tab writes: a row that an arrow key or the mouse moved to, then what the hint writes with no
/// row chosen, then the preselected row. Undefined when Tab writes nothing.
export function tabInsert(state: Pick<EnterState, "hint" | "highlight" | "listShown">) {
  const row = highlightedRow(state);
  const moved = state.highlight.kind === "moved" ? row?.insert : undefined;
  return moved ?? state.hint.tab ?? row?.insert;
}

/// A ready or planning command accepts a row only when an arrow key or the mouse moved the
/// highlight, or when the caret word is part of a listed value.
export function enterResult(state: EnterState): EnterResult {
  const row = highlightedRow(state);
  const typed = state.text.slice(state.hint.start, state.caret).replace(/\s+/g, " ").trimStart();
  const signable = state.preview === "ready" || state.preview === "planning";
  const asked =
    !signable || state.highlight.kind === "moved" || completesCaretWord(state.hint.items, typed);

  if (row !== undefined && asked) return { kind: "insert", insert: row.insert };
  if (state.preview === "ready") return { kind: "sign" };
  if (state.preview === "incomplete" && state.hint.tab !== null)
    return { kind: "insert", insert: state.hint.tab };

  return { kind: "nothing" };
}
