// Splits a command into words. A quoted run belongs to one word, so `"Bunker Coin"` is one word,
// and so is `memo="hello there"`. A quote that is not closed runs to the end of the command. A
// comma separates words as a space does, so `devUSDC,` is one word and `a,b` is two. A comma
// between two digits stays in its number, as in `1,000`.

/// One word of a command: its value without quotes, and where its raw text starts and ends.
export interface Word {
  value: string;
  start: number;
  end: number;
}

const WORD = /(?:"[^"]*(?:"|$)|(?<=\d),(?=\d)|[^\s",])+/g;

export function wordsOf(text: string): Word[] {
  return [...text.matchAll(WORD)].map((match) => ({
    value: match[0].replaceAll('"', ""),
    start: match.index,
    end: match.index + match[0].length,
  }));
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
}

export function caretWord(text: string, words: Word[], caret: number): CaretWord {
  const index = words.findIndex((word) => word.start <= caret && caret <= word.end);
  const word = words[index];
  if (word !== undefined) {
    return { index, word, typed: text.slice(word.start, caret).replaceAll('"', "") };
  }

  return {
    index: words.filter((before) => before.end < caret).length,
    word: { value: "", start: caret, end: caret },
    typed: "",
  };
}
