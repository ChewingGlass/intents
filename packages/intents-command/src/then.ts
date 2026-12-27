// The keyword `then`, which writes several steps of one plan in one command (`DESIGN.md`, 4.1).
// The wallet plans the first step, keeps it as an earlier step, and reads the rest as the next
// command, as the "Add a next step" button does.

import { THEN } from "#/model/grammar";
import type { CommandContext } from "./context";
import { parse } from "./parse";
import { checked } from "./problems";
import { type Word, wordsOf } from "./words";

export interface StepSplit {
  /// The first step's command, without the keyword.
  command: string;
  /// The text after the keyword and where it starts, or `null` when the text holds one step.
  next: { start: number; text: string } | null;
}

const isKeyword = (text: string, word: Word) =>
  text.slice(word.start, word.end).toLowerCase() === THEN;

function missesNothing(words: Word[], context: CommandContext): boolean {
  const parsed = parse(words, context);
  return parsed.action !== null && checked(parsed, context).missing.length === 0;
}

/// `then` ends a step only as a whole word without quotes, after a command that misses nothing: it
/// has a verb, and each required slot and option holds a value. A wrong value does not stop the
/// split, so that step shows its own problem. A free-text value holds the word "then" only before
/// its command misses nothing, or in quotes. An empty command misses its verb, so in `then then`
/// the second word starts the next command. A multisig's page plans one command, so there `then`
/// is an ordinary word.
export function firstStep(text: string, context: CommandContext): StepSplit {
  const words = wordsOf(text);
  const keyword =
    context.scope.kind === "wallet"
      ? words.find(
          (word, at) => isKeyword(text, word) && missesNothing(words.slice(0, at), context)
        )
      : undefined;
  if (keyword === undefined) return { command: text, next: null };

  return {
    command: text.slice(0, keyword.start),
    next: { start: keyword.end, text: text.slice(keyword.end) },
  };
}
