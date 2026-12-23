// The display or the guarantee of a signed text, as a page writes it around the text. A template prints
// one form for each value, so a page corrects what reads badly. The signed text keeps its own words.

/// `{step 1 received}`, as the signed text writes an amount that an earlier step's landing decides.
/// A display can write "of" between an amount and its token.
const EARLIER_AMOUNT = /\{step (\d+) [\w.]+\}(?: of\b)?/g;

/// The amount in a guarantee, after its token: `the SOL of {step 1 received}`.
const EARLIER_TOKEN = /\bthe (\S+) of \{step (\d+) [\w.]+\}/g;

/// A template always writes the plural of a unit of time.
const ONE_UNIT_OF_TIME = /(?<![^\s(])1 (second|minute|hour|day|week)s\b/g;

export function displayWords(text: string): string {
  return text
    .replace(EARLIER_TOKEN, "all of step $2's $1")
    .replace(EARLIER_AMOUNT, "all of step $1's")
    .replace(ONE_UNIT_OF_TIME, "1 $1");
}

/// The displays of a plan as one title.
export function displayTitle(displays: readonly string[]): string {
  return displays.map(displayWords).join("; ");
}
