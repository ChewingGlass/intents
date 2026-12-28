// The keyword `then`, which writes several steps of one plan in one command (`DESIGN.md`, 4.1).
// The wallet keeps the first step as an earlier step, plans it in the background, and reads the
// rest as the next command, as the "Add a next step" button does.

import { THEN } from "#/model/grammar";
import type { CommandContext } from "./context";
import { quotedChips } from "./fill/quote-reads";
import { type Parsed, parse } from "./parse";
import { checked } from "./problems";
import { quotedTransaction, quotedWords, quoteFor, quoteKey } from "./quotes";
import { type Word, wordsOf } from "./words";

export interface StepSplit {
  /// The first step's command, without the keyword.
  command: string;
  /// The text after the keyword and where it starts, or `null` when the text holds one step.
  next: { start: number; text: string } | null;
}

const isKeyword = (text: string, word: Word) =>
  text.slice(word.start, word.end).toLowerCase() === THEN;

/// Whether the command misses nothing that the person must write. An input that a read fills is
/// not missing, because the wallet writes it when the read answers.
function missesNothing(words: Word[], context: CommandContext): boolean {
  const parsed = parse(words, context);
  if (parsed.action === null) return false;

  const read = new Set(quotedChips(parsed).map((chip) => chip.key));
  return checked(parsed, context).missing.every((key) => read.has(key));
}

/// `then` ends a step only as a whole word without quotes, after a command that misses nothing: it
/// has a verb, and each required slot and option holds a value or is one that a read fills. A wrong
/// value does not stop the split, so that step shows its own problem. A free-text value holds the
/// word "then" only before its command misses nothing, or in quotes. An empty command misses its
/// verb, so in `then then` the second word starts the next command. A multisig's page plans one
/// command, so there `then` is an ordinary word.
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

/// `text` with each input of its first step that a read fills written from the read's quote, as the
/// quote's row writes it. `null` while a read has not answered or failed, or when the first step
/// misses no such input. `parsed` is the first step's command.
export function withQuotedFirstStep(
  text: string,
  split: StepSplit,
  parsed: Parsed,
  context: CommandContext
): string | null {
  if (split.next === null) return null;

  const missing = new Set(checked(parsed, context).missing);
  const { action, values, acting } = quotedTransaction(parsed);
  const command = quoteKey(action, values, acting);
  const empty = quotedChips(parsed).filter((chip) => missing.has(chip.key));
  const written = empty.flatMap(({ quoted }) => {
    const quote = quoteFor(context.quotes, quoted.option.slot.key, command);
    return quote?.kind === "quoted" ? [quotedWords(quoted.option, quote)] : [];
  });
  if (empty.length === 0 || written.length < empty.length) return null;

  return [split.command.trimEnd(), ...written, text.slice(split.command.length)].join(" ");
}
