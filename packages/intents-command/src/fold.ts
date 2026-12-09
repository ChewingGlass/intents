// A filler word that the person types again right after a row wrote it, as in "issue 10 bnkr to to",
// folds into the one that the row wrote. The parse reads either text alike, so only the box's text
// changes.

import type { CommandContext } from "./context";
import { type Placement, parse } from "./parse";
import { wordsOf } from "./words";

/// The command after a space at its end. Two equal filler words before the space become one.
export function foldedFiller(text: string, caret: number, context: CommandContext): Placement {
  const kept = { text, caret };
  if (caret !== text.length || !text.endsWith(" ")) return kept;

  const words = wordsOf(text);
  const last = words.at(-1);
  const before = words.at(-2);
  if (last === undefined || before === undefined) return kept;
  if (last.value.toLowerCase() !== before.value.toLowerCase()) return kept;

  const { roles } = parse(words, context);
  const fillers = roles.at(-1)?.kind === "word" && roles.at(-2)?.kind === "word";
  if (!fillers) return kept;

  const folded = `${text.slice(0, before.end)} `;
  return { text: folded, caret: folded.length };
}
