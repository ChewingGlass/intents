// Splits a command into words. A quoted run belongs to one word, so `"Bunker Coin"` is one word,
// and so is `memo="hello there"`. A quote that is not closed runs to the end of the command. A
// comma separates words as a space does, so `devUSDC,` is one word and `a,b` is two. A comma
// between two digits stays in its number, as in `1,000`. The parse reads a word after a comma as
// the next value of a list slot.

/// One word of a command: its value without quotes, and where its raw text starts and ends.
export interface Word {
  value: string;
  start: number;
  end: number;
  commaBefore: boolean;
}

const WORD = /(?:"[^"]*(?:"|$)|(?<=\d),(?=\d)|[^\s",])+/g;

const commaBetween = (text: string, from: number, to: number) => text.slice(from, to).includes(",");

export function wordsOf(text: string): Word[] {
  const matches = [...text.matchAll(WORD)];
  return matches.map((match, index) => {
    const previous = matches[index - 1];
    const previousEnd = previous === undefined ? 0 : previous.index + previous[0].length;
    return {
      value: match[0].replaceAll('"', ""),
      start: match.index,
      end: match.index + match[0].length,
      commaBefore: previous !== undefined && commaBetween(text, previousEnd, match.index),
    };
  });
}

/// A value as one word: quoted when it holds a space or a comma, or is empty.
export function quoted(value: string): string {
  return value === "" || /[\s,]/.test(value) ? `"${value}"` : value;
}

/// The word the caret is in, and its index. A caret after a space is in a new, empty word.
export interface CaretWord {
  index: number;
  word: Word;
  /** The part of the word before the caret, without quotes. */
  typed: string;
  /** The values of the words after the caret word. */
  later: string[];
}

export function caretWord(text: string, words: Word[], caret: number): CaretWord {
  const index = words.findIndex((word) => word.start <= caret && caret <= word.end);
  const word = words[index];
  if (word !== undefined) {
    const typed = text.slice(word.start, caret).replaceAll('"', "");
    return { index, word, typed, later: words.slice(index + 1).map((one) => one.value) };
  }

  const before = words.filter((word) => word.end < caret);
  const previousEnd = before.at(-1)?.end;
  const commaBefore = previousEnd !== undefined && commaBetween(text, previousEnd, caret);
  return {
    index: before.length,
    word: { value: "", start: caret, end: caret, commaBefore },
    typed: "",
    later: words.slice(before.length).map((one) => one.value),
  };
}
