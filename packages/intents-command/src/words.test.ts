import { describe, expect, it } from "vitest";

import { caretWord, quoted, wordsOf } from "#/words";

const values = (text: string) => wordsOf(text).map((word) => word.value);

describe("wordsOf", () => {
  it("splits on spaces", () => {
    expect(values("send  5 usdc ")).toEqual(["send", "5", "usdc"]);
  });

  it("keeps a quoted run as one word, without its quotes", () => {
    expect(values('create "Bunker Coin" BNKR 1000000')).toEqual([
      "create",
      "Bunker Coin",
      "BNKR",
      "1000000",
    ]);
  });

  it("keeps a quoted value inside a word", () => {
    expect(values('memo note="hello there" x')).toEqual(["memo", "note=hello there", "x"]);
  });

  it("reads a comma as a separator, except inside a number or quotes", () => {
    expect(values("swap 1 sol for devUSDC,")).toEqual(["swap", "1", "sol", "for", "devUSDC"]);
    expect(values("usdc,sol, bonk")).toEqual(["usdc", "sol", "bonk"]);
    expect(values('send 1,000 usdc memo "a, b"')).toEqual([
      "send",
      "1,000",
      "usdc",
      "memo",
      "a, b",
    ]);
  });

  it("marks a word that a comma separates from the word before it", () => {
    const commas = (text: string) => wordsOf(text).map((word) => word.commaBefore);
    expect(commas("of a, b,c d")).toEqual([false, false, true, true, false]);
    expect(commas("send 1,000 usdc")).toEqual([false, false, false]);
  });

  it("runs an open quote to the end", () => {
    const words = wordsOf('launch "My Co');
    expect(words.map((word) => word.value)).toEqual(["launch", "My Co"]);
    expect(words[1]).toMatchObject({ start: 7, end: 13 });
  });
});

describe("quoted", () => {
  it("quotes a value with a space or an empty value", () => {
    expect(quoted("Bunker Coin")).toBe('"Bunker Coin"');
    expect(quoted("")).toBe('""');
    expect(quoted("BNKR")).toBe("BNKR");
    expect(quoted("a,b")).toBe('"a,b"');
  });
});

describe("caretWord", () => {
  it("finds the word the caret is in, and what precedes the caret", () => {
    const text = "send 5 usdc";
    expect(caretWord(text, wordsOf(text), 9)).toMatchObject({ index: 2, typed: "us" });
  });

  it("starts a new word after a space", () => {
    const text = "send 5 ";
    expect(caretWord(text, wordsOf(text), 7)).toMatchObject({ index: 2, typed: "" });
  });

  it("marks a new word after a comma", () => {
    for (const text of ["of a,", "of a, "]) {
      expect(caretWord(text, wordsOf(text), text.length).word.commaBefore).toBe(true);
    }
    expect(caretWord("of a ", wordsOf("of a "), 5).word.commaBefore).toBe(false);
  });

  it("reads a quoted word without its quotes", () => {
    const text = 'create "Bun';
    expect(caretWord(text, wordsOf(text), text.length)).toMatchObject({ index: 1, typed: "Bun" });
  });
});
