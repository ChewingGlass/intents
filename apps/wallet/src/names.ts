// An address as the page names it outside a signed text, as the signed text names it: a label of the
// vault's book stands alone, because the registry holds each label of a book once. A suggested name
// carries the short address, because anyone can give a token or a list entry any name.

import { isAddress, short } from "@intents/command/model/addresses";
import type { Holding } from "@intents/command/model/holdings";

import type { WalletState } from "@/data";
import { SOL_MINT } from "@/tokens";

export type ShownName =
  | { kind: "native"; label: string }
  | { kind: "book"; label: string }
  | { kind: "suggested"; label: string; short: string }
  | { kind: "unnamed"; short: string };

type Naming = Pick<WalletState, "book" | "offered" | "holdings" | "siblings">;

const SOL_NAME: ShownName = { kind: "native", label: "SOL" };

/// A token's symbol is its whole mint when nothing names it (`devnet/token-names.ts`).
function suggestedName(address: string, wallet: Naming, holdings: readonly Holding[]) {
  const held = [...holdings, ...wallet.holdings].find((holding) => holding.mint === address);
  if (held !== undefined && held.symbol !== address) return held.symbol;

  return [...(wallet.offered?.lists.values() ?? [])]
    .flat()
    .find((entry) => entry.address === address)?.label;
}

/// `holdings` go first, so a multisig's command names its own tokens. The spec names native SOL in
/// every text, so SOL stands alone.
export function shownName(
  address: string,
  wallet: Naming,
  holdings: readonly Holding[] = []
): ShownName {
  if (address === SOL_MINT) return SOL_NAME;

  const booked = wallet.book.find((entry) => entry.address === address);
  if (booked !== undefined) return { kind: "book", label: booked.name };

  const sibling = wallet.siblings?.find((entry) => entry.address === address);
  if (sibling !== undefined) return { kind: "book", label: sibling.name };

  const suggested = suggestedName(address, wallet, holdings);
  return suggested === undefined
    ? { kind: "unnamed", short: short(address) }
    : { kind: "suggested", label: suggested, short: short(address) };
}

export function nameText(name: ShownName): string {
  switch (name.kind) {
    case "native":
    case "book":
      return name.label;
    case "suggested":
      return `${name.label} (${name.short})`;
    case "unnamed":
      return name.short;
  }
}

/// A whole address, or a short one as `short` and the service's displays write it, that no other
/// base58 letter touches.
const ADDRESS_RUN =
  /(?<![1-9A-HJ-NP-Za-km-z])(?:[1-9A-HJ-NP-Za-km-z]{32,44}|[1-9A-HJ-NP-Za-km-z]{4}…[1-9A-HJ-NP-Za-km-z]{4})(?![1-9A-HJ-NP-Za-km-z])/g;

/// The address that a run writes: itself when it decodes to 32 bytes, or the one address of
/// `printed` whose short form it is.
function addressOf(run: string, printed: readonly string[]): string | undefined {
  if (isAddress(run)) return run;

  const matches = [...new Set(printed.filter((address) => short(address) === run))];
  return matches.length === 1 ? matches[0] : undefined;
}

/// `{step 1 received}`, as the signed text writes an amount that an earlier step's landing decides.
/// A display can write "of" between an amount and its token.
const EARLIER_AMOUNT = /\{step (\d+) [\w.]+\}(?: of\b)?/g;

/// The amount in a guarantee, after its token: `the SOL of {step 1 received}`.
const EARLIER_TOKEN = /\bthe (\S+) of \{step (\d+) [\w.]+\}/g;

function plainAmounts(text: string): string {
  return text
    .replace(EARLIER_TOKEN, "all of step $2's $1")
    .replace(EARLIER_AMOUNT, "all of step $1's");
}

/// A run of text, or an address in it with the name that the page shows for it. `start` is the
/// part's offset in the text, so it keys the part.
export type NamedPart =
  | { kind: "text"; start: number; text: string }
  | { kind: "address"; start: number; address: string; name: ShownName };

/// The text split at each address in it that `namedText` names, so the page can draw each address
/// with a copy button. An amount from an earlier step reads as words.
export function namedParts(
  written: string,
  wallet: Naming,
  holdings: readonly Holding[] = [],
  printed: readonly string[] = []
): NamedPart[] {
  const text = plainAmounts(written);
  const runs = [...text.matchAll(ADDRESS_RUN)].flatMap((match) => {
    const address = addressOf(match[0], printed);
    if (address === undefined) return [];

    const name = shownName(address, wallet, holdings);
    return [{ start: match.index, end: match.index + match[0].length, address, name }];
  });
  const gaps = runs.map((run, index) => text.slice(runs[index - 1]?.end ?? 0, run.start));
  const between = runs.flatMap((run, index): NamedPart[] => [
    { kind: "text", start: runs[index - 1]?.end ?? 0, text: gaps[index] ?? "" },
    { kind: "address", start: run.start, address: run.address, name: run.name },
  ]);
  const end = runs.at(-1)?.end ?? 0;
  const tail: NamedPart = { kind: "text", start: end, text: text.slice(end) };

  return [...between, tail].filter((part) => part.kind === "address" || part.text !== "");
}

/// A history row names its addresses as its signed text did. The service renders the row's display
/// with the labels that the call's hints chose when the owner signed. So the page adds no label of
/// today's book and no suggested name, which a later label action can change.
export function signedParts(text: string, printed: readonly string[]): NamedPart[] {
  return namedParts(text, NAMES_AT_SIGNING, [], printed);
}

const NAMES_AT_SIGNING: Naming = { book: [], offered: null, holdings: [] };

/// The text with each address in it named, such as a guarantee or a display, which name only what
/// the signer's own book labels. A display writes an address short, so `printed` lists the intent's
/// own addresses, and a short run that none of them writes stays as it is.
export function namedText(
  text: string,
  wallet: Naming,
  holdings: readonly Holding[] = [],
  printed: readonly string[] = []
): string {
  return namedParts(text, wallet, holdings, printed)
    .map((part) => (part.kind === "text" ? part.text : nameText(part.name)))
    .join("");
}

/// The displays of a plan as one title. A display's template always writes "hours", so the title
/// corrects a count of one. The signed text keeps its own words.
export function displayTitle(displays: readonly string[]): string {
  return displays.map((display) => display.replace(/(?<= )1 hours$/, "1 hour")).join("; ");
}

/// The addresses among an intent's inputs, alone or in a list.
export function inputAddresses(inputs: Readonly<Record<string, unknown>>): string[] {
  return Object.values(inputs)
    .flatMap((value) => (Array.isArray(value) ? value : [value]))
    .filter((value): value is string => typeof value === "string" && isAddress(value));
}
