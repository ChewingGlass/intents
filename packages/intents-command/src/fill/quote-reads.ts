// The quote reads of a command, which suggest each bound that the person states. A read that fails
// is a failed quote of each input that it would suggest, so the input shows why it has no row. When
// no implementation applies, or several do, no quote can read. The wallet then selects a route
// (`routes.ts`), and each quote holds that fit.

import { type InterfaceDefinition, isReadAmount } from "@sdp/intents-client/service";
import { choicesFor, type SlotContext } from "#/choices";
import type { CommandContext } from "#/context";
import { isAddress } from "#/model/addresses";
import type { OptionStep } from "#/model/grammar";
import { unitsText } from "#/model/holdings";
import {
  type Input,
  referencedInput,
  referencedOutput,
  roleOf,
  unitMintOutput,
} from "#/model/inputs";
import type { Parsed } from "#/parse";
import { checked } from "#/problems";
import {
  boundOf,
  commandQuoteKey,
  NO_QUOTES,
  type Quote,
  type Quotes,
  quotedOptions,
  quotedTransaction,
  quoteFor,
  quoteKey,
} from "#/quotes";
import { type Fit, fitProblem } from "./fit";
import { quotedCommand } from "./prepare";
import { quotedBy } from "./provenance";
import { type RouteFill, routable, routesOf } from "./routes";
import type { CommandService } from "./service";

/// A stated bound and the read output that suggests it.
interface QuotedInput {
  input: Input;
  option: OptionStep;
  read: string;
  output: string;
}

/// What the command states, and what the quote's read reports.
interface KnownValues {
  inputs: Record<string, unknown>;
  outputs: Record<string, unknown>;
}

/// The command that a quote is for, and the service that reads a mint's decimals.
interface QuoteContext {
  slot: SlotContext;
  service: CommandService;
}

type ReadOutcome =
  | { read: string; source: string; outputs: Record<string, unknown> }
  | { read: string; error: string };

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

function quotedInputs(parsed: Parsed): QuotedInput[] {
  const { action } = parsed;
  if (action === null) return [];

  return quotedOptions(action).flatMap((option) => {
    const input = action.definition.inputs.find((entry) => entry.name === option.slot.key);
    const role = input === undefined ? null : roleOf(input);
    if (input === undefined || role?.kind !== "read") return [];

    return [{ input, option, read: role.read, output: role.output }];
  });
}

/// The mint of an amount: its mint's input, the output of this read that fills that input, or an
/// output that the quote reports, such as a stake pool's mint.
function unitMint(quoted: QuotedInput, known: KnownValues, definition: InterfaceDefinition) {
  const unit = quoted.input.display?.amount;
  if (unit === undefined || !("mint" in unit)) return undefined;

  const filled = unitMintOutput(definition, quoted.input);
  if (filled !== null)
    return filled.read === quoted.read ? known.outputs[filled.output] : undefined;

  const reference = referencedInput(unit.mint);
  const output = referencedOutput(unit.mint);
  if (reference !== null) return known.inputs[reference];

  return output === null ? unit.mint : known.outputs[output];
}

/// A quoted address as the slot reads it: the word of the choice that names it, such as a mint's
/// symbol. An address that no choice names stays whole, because the slot reads only that.
function quotedWord(quoted: QuotedInput, text: string, slot: SlotContext): string {
  if (!isAddress(text)) return text;

  return choicesFor(quoted.option.slot, slot).find((choice) => choice.value === text)?.key ?? text;
}

/// The output as the command takes it: a decimal in an amount slot, and base units in any other.
/// The wallet reads the decimals of an amount that the quote reports in base units only.
async function quotedValue(
  quoted: QuotedInput,
  value: unknown,
  known: KnownValues,
  context: QuoteContext
): Promise<Pick<Extract<Quote, { kind: "quoted" }>, "text" | "decimals"> | null> {
  const amount = quoted.option.slot.type.kind === "amount";
  if (isReadAmount(value))
    return amount
      ? { text: unitsText(BigInt(value.amount), value.decimals), decimals: value.decimals }
      : { text: value.amount, decimals: null };

  if (typeof value !== "string" && typeof value !== "number") return null;
  if (!amount) return { text: quotedWord(quoted, String(value), context.slot), decimals: null };

  const mint = unitMint(quoted, known, context.slot.action.definition);
  if (typeof mint !== "string") return null;

  const decimals = await context.service.mintDecimals(mint);
  return { text: unitsText(BigInt(value), decimals), decimals };
}

async function quoteOf(
  quoted: QuotedInput,
  outcomes: ReadOutcome[],
  inputs: Record<string, unknown>,
  context: QuoteContext
): Promise<Quote> {
  const outcome = outcomes.find((entry) => entry.read === quoted.read);
  if (outcome === undefined)
    return { kind: "failed", message: `the ${quoted.read} read did not run` };
  if ("error" in outcome)
    return { kind: "failed", message: `the ${quoted.read} read failed: ${outcome.error}` };

  const known = { inputs, outputs: outcome.outputs };
  const value = await quotedValue(quoted, outcome.outputs[quoted.output], known, context);
  if (value === null)
    return { kind: "failed", message: `the ${quoted.read} read gave no ${quoted.output}` };

  const bound = boundOf(context.slot.action.definition, quoted.input.name);
  return { kind: "quoted", ...value, bound, source: outcome.source };
}

function failedEach(quoted: QuotedInput[], message: string): ReadonlyMap<string, Quote> {
  const failed: Quote = { kind: "failed", message };
  return new Map(quoted.map((one) => [one.option.slot.key, failed]));
}

/// The route that selection found, as an unrouted quote of each quoted input.
async function unroutedEach(
  parsed: Parsed,
  quoted: QuotedInput[],
  fill: RouteFill,
  unmatched: string
): Promise<ReadonlyMap<string, Quote>> {
  const fit = await routesOf(parsed, fill);
  const problem = fitProblem(parsed, fit);
  if (problem === null) return failedEach(quoted, unmatched);

  const unrouted: Quote = { kind: "unrouted", key: problem.key, message: problem.message, fit };
  return new Map(quoted.map((one) => [one.option.slot.key, unrouted]));
}

/// The fit that an unrouted quote of the command as it stands holds, or `undefined` without one.
export function quotedFit(parsed: Parsed, quotes: Quotes): Fit | undefined {
  const command = quoteKey(parsed.action, parsed.values, parsed.acting.address);
  const unrouted = quotedInputs(parsed)
    .map((one) => quoteFor(quotes, one.option.slot.key, command))
    .find((quote) => quote?.kind === "unrouted");

  return unrouted?.kind === "unrouted" ? unrouted.fit : undefined;
}

/// The quoted transaction must hold every value except its stated bounds.
export function quotesWanted(parsed: Parsed, context: CommandContext): boolean {
  const transaction = quotedTransaction(parsed);
  const quoted = new Set(quotedInputs(transaction).map((one) => one.option.slot.key));
  if (quoted.size === 0) return false;

  const found = checked(transaction, { ...context, quotes: NO_QUOTES });
  const others = (key: string) => !quoted.has(key);
  return !found.missing.some(others) && !Object.keys(found.problems).some(others);
}

async function readQuotes(
  parsed: Parsed,
  quoted: QuotedInput[],
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<ReadonlyMap<string, Quote>> {
  const { action } = parsed;
  if (action === null) return new Map();

  const found = await quotedCommand(parsed, context, service, feePayer);
  if (found.kind === "problem" && routable(parsed, found.matches))
    return unroutedEach(parsed, quoted, { context, service, feePayer }, found.message);

  if (found.kind === "problem") return failedEach(quoted, found.message);

  const outcomes = await Promise.all(
    found.applied.reads.map(
      (pending): Promise<ReadOutcome> =>
        service.read(pending.body).then(
          (answer) => ({
            read: pending.read.name,
            source: quotedBy(pending, action, context.offered),
            outputs: answer.outputs,
          }),
          (error: unknown) => ({ read: pending.read.name, error: errorText(error) })
        )
    )
  );

  const own: QuoteContext = {
    slot: { context, action, values: parsed.values, acting: parsed.acting },
    service,
  };
  const quotes = await Promise.all(
    quoted.map(
      async (one) =>
        [one.option.slot.key, await quoteOf(one, outcomes, found.applied.inputs, own)] as const
    )
  );
  return new Map(quotes);
}

/// The quotes of the command's stated bounds. The reads go in one batch. Any failure is a failed
/// quote, so it shows on each input that the quote would suggest.
export async function quotesOf(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Quotes> {
  const transaction = quotedTransaction(parsed);
  const command = commandQuoteKey(parsed);
  const quoted = quotedInputs(transaction);
  const payer = parsed.nested === null ? feePayer : transaction.acting.address;

  try {
    return { command, inputs: await readQuotes(transaction, quoted, context, service, payer) };
  } catch (error) {
    return { command, inputs: failedEach(quoted, errorText(error)) };
  }
}
