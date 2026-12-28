// A quote read suggests each bound that the person states, such as a deposit's minimum shares
// (`DESIGN.md`, "Signing and settlement trust boundaries"). The wallet never writes a quote into
// the intent. A row offers it, and the person accepts it into the command. A quote belongs to the
// command that it was read for, and a value that the person typed never changes the quote.

import type { InterfaceDefinition } from "@intents/client/service";
import { z } from "zod";

import { type Acting, actingKey } from "#/context";
import type { Fit } from "#/fill/fit";
import type { Action } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import type { OptionStep } from "#/model/grammar";
import type { Parsed } from "#/parse";

/// How a stated value relates to its quote: a floor that the person receives, a ceiling that the
/// person pays, or a value without an order, such as a mint.
export type Bound = "minimum" | "maximum" | "unordered";

/// `text` is the value as the command takes it. `decimals` places its point, and is null for base
/// units. `source` names who quoted it, such as "quoted by kamino lend, 1% slippage".
/// An unrouted quote did not read, because no implementation applies without an open option. It
/// holds the fit of that option, and `key` names the option that its problem is about.
export type Quote =
  | { kind: "quoted"; text: string; decimals: number | null; bound: Bound; source: string }
  | { kind: "failed"; message: string }
  | { kind: "unrouted"; key: string; message: string; fit: Fit };

/// How a row and a line name a quoted value. An address that the slot reads only whole shows short.
export const quoteLabel = (quote: Extract<Quote, { kind: "quoted" }>): string =>
  isAddress(quote.text) ? short(quote.text) : quote.text;

/// The words that write a quoted value into the command, as the quote's row inserts them.
export const quotedWords = (option: OptionStep, quote: Extract<Quote, { kind: "quoted" }>) =>
  [...option.words, quote.text].join(" ");

/// A quote as the command stands: its own, or one read for another command.
export type QuoteState = Quote | { kind: "outdated" };

/// `command` is the `quoteKey` of the command that the quotes were read for.
export interface Quotes {
  command: string;
  inputs: ReadonlyMap<string, Quote>;
}

export const NO_QUOTES: Quotes = { command: "", inputs: new Map() };

export function quotedTransaction(parsed: Parsed): Parsed {
  return parsed.nested?.parsed ?? parsed;
}

export function commandQuoteKey(parsed: Parsed): string {
  const { action, values, acting } = quotedTransaction(parsed);
  return quoteKey(action, values, acting);
}

/// The options that a quote suggests: each bound that the person must state.
export const quotedOptions = (action: Action): OptionStep[] =>
  action.phrase.options.filter((option) => option.required === true);

/// What a quote depends on: the action, every value but the quoted ones, and who acts.
export function quoteKey(
  action: Action | null,
  values: Readonly<Record<string, string>>,
  acting: Acting
): string {
  if (action === null) return "";

  const quoted = new Set(quotedOptions(action).map((option) => option.slot.key));
  const read = Object.entries(values).filter(([key]) => !quoted.has(key));
  return JSON.stringify([action.id, Object.fromEntries(read), actingKey(acting)]);
}

const InflowMinimum = z.object({ inflow: z.object({ min: z.string() }) });
const OutflowMaximum = z.object({ outflow: z.object({ max: z.string() }) });

export function boundOf(definition: InterfaceDefinition, input: string): Bound {
  const reference = `{inputs.${input}}`;
  const conditions = definition.postConditions;
  if (conditions.some((check) => InflowMinimum.safeParse(check).data?.inflow.min === reference))
    return "minimum";
  if (conditions.some((check) => OutflowMaximum.safeParse(check).data?.outflow.max === reference))
    return "maximum";

  return "unordered";
}

/// The quote of an input when it was read for the command as it stands. A quote of another
/// command is out of date, and suggests nothing.
export function quoteFor(quotes: Quotes, key: string, command: string): QuoteState | undefined {
  const quote = quotes.inputs.get(key);
  if (quote === undefined) return undefined;

  return quotes.command === command ? quote : { kind: "outdated" };
}
