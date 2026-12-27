// What accepting a row of the list writes. A key writes the row's text over the caret word. A click
// writes the whole command again from its values, so the order of the clicks does not show.

import type { CommandContext } from "./context";
import { acceptedPlacement } from "./jump";
import type { Placement } from "./parse";
import type { Hint } from "./suggest";
import { firstStep } from "./then";
import { wordsOf } from "./words";

/// The words after the caret without the filler words that an accepted row already ends with, such
/// as the `for` of "sol for " before "for usdc". The row's first word is its value and always stays.
function withoutRepeat(insert: string, after: string): string {
  const inserted = wordsOf(insert).slice(1);
  const following = wordsOf(after);
  const lower = (text: string) => text.toLowerCase();
  const overlap = [...inserted.keys()]
    .map((index) => inserted.length - index)
    .find((count) =>
      inserted
        .slice(-count)
        .every((word, at) => lower(word.value) === lower(following[at]?.value ?? ""))
    );
  const last = overlap === undefined ? undefined : following[overlap - 1];

  return last === undefined ? after : after.slice(last.end).trimStart();
}

/// The command with `insert` over the hint's range. An empty insert, such as leaving the options
/// out, also drops the space before the caret. An insert that ends in a word, such as a list value,
/// keeps the caret after that word and a space before the next word.
export function replacedText(text: string, hint: Hint, insert: string): Placement {
  const typed = text.slice(0, hint.start);
  const before = insert === "" ? typed.trimEnd() : typed;
  const after = withoutRepeat(insert, text.slice(hint.end).trimStart());
  const gap = /\S$/.test(insert) && /^[^\s,]/.test(after) ? " " : "";
  return { text: before + insert + gap + after, caret: before.length + insert.length };
}

/// `written`: the command written again from its values. `replaced`: the insert over the caret word,
/// for a command that cannot be written again, such as one that holds a nested command or a `then`.
export type Accepted =
  | { kind: "written"; placement: Placement }
  | { kind: "replaced"; placement: Placement };

export function acceptedRow(
  text: string,
  hint: Hint,
  insert: string,
  context: CommandContext
): Accepted {
  const replaced = replacedText(text, hint, insert);
  if (firstStep(replaced.text, context).next !== null)
    return { kind: "replaced", placement: replaced };

  const filled = hint.active?.kind === "slot" ? hint.active.key : null;
  const written = acceptedPlacement(replaced.text, filled, insert !== "", context);

  return written === null
    ? { kind: "replaced", placement: replaced }
    : { kind: "written", placement: written };
}
