// The quote reads of a command, which suggest each bound that the person states. A read that fails
// is a failed quote of each input that it would suggest, so the input shows why it has no row. When
// no implementation applies without an open option, such as a swap's pool, no quote can read. The
// wallet then tries the option's listed choices, and each quote holds that fit.

import { isReadAmount } from "@sdp/intents-client/service";
import type { CommandContext } from "#/context";
import { implementationName } from "#/model/actions";
import type { OptionStep } from "#/model/grammar";
import { unitsText } from "#/model/holdings";
import { type Input, referencedInput, roleOf } from "#/model/inputs";
import type { Parsed } from "#/parse";
import { checked } from "#/problems";
import {
  boundOf,
  NO_QUOTES,
  type Quote,
  type Quotes,
  quotedOptions,
  quoteFor,
  quoteKey,
} from "#/quotes";
import { type Fit, fitOf, fitProblem, noneApplies } from "./fit";
import { type PendingRead, quotedCommand } from "./prepare";
import type { CommandService } from "./service";

/// A stated bound and the read output that suggests it.
interface QuotedInput {
  input: Input;
  option: OptionStep;
  read: string;
  output: string;
}

type ReadOutcome =
  | { read: string; source: string; outputs: Record<string, unknown> }
  | { read: string; error: string };

/// The words that name a read's source, from its bound implementation's name.
function sourceOf(pending: PendingRead): string {
  const [id = ""] = (pending.body.implementation ?? "").split("@");
  const name = id === "" ? "" : implementationName(id, pending.read.interface);
  return name === ""
    ? `suggested from the ${pending.read.name}`
    : `suggested from the ${name} ${pending.read.name}`;
}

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

/// The decimals of an amount that the quote reports in base units only, from its mint's input.
async function unitDecimals(
  input: Input,
  inputs: Record<string, unknown>,
  service: CommandService
): Promise<number | null> {
  const unit = input.display?.amount;
  if (unit === undefined || !("mint" in unit)) return null;

  const reference = referencedInput(unit.mint);
  const mint = reference === null ? unit.mint : inputs[reference];
  return typeof mint === "string" ? service.mintDecimals(mint) : null;
}

/// The output as the command takes it: a decimal in an amount slot, and base units in any other.
async function quotedValue(
  quoted: QuotedInput,
  value: unknown,
  inputs: Record<string, unknown>,
  service: CommandService
): Promise<Pick<Extract<Quote, { kind: "quoted" }>, "text" | "decimals"> | null> {
  const amount = quoted.option.slot.type.kind === "amount";
  if (isReadAmount(value))
    return amount
      ? { text: unitsText(BigInt(value.amount), value.decimals), decimals: value.decimals }
      : { text: value.amount, decimals: null };

  if (typeof value !== "string" && typeof value !== "number") return null;
  if (!amount) return { text: String(value), decimals: null };

  const decimals = await unitDecimals(quoted.input, inputs, service);
  return decimals === null ? null : { text: unitsText(BigInt(value), decimals), decimals };
}

async function quoteOf(
  quoted: QuotedInput,
  outcomes: ReadOutcome[],
  inputs: Record<string, unknown>,
  context: { definition: Parameters<typeof boundOf>[0]; service: CommandService }
): Promise<Quote> {
  const outcome = outcomes.find((entry) => entry.read === quoted.read);
  if (outcome === undefined)
    return { kind: "failed", message: `the ${quoted.read} read did not run` };
  if ("error" in outcome)
    return { kind: "failed", message: `the ${quoted.read} read failed: ${outcome.error}` };

  const value = await quotedValue(quoted, outcome.outputs[quoted.output], inputs, context.service);
  if (value === null)
    return { kind: "failed", message: `the ${quoted.read} read gave no ${quoted.output}` };

  const bound = boundOf(context.definition, quoted.input.name);
  return { kind: "quoted", ...value, bound, source: outcome.source };
}

function failedEach(quoted: QuotedInput[], message: string): ReadonlyMap<string, Quote> {
  const failed: Quote = { kind: "failed", message };
  return new Map(quoted.map((one) => [one.option.slot.key, failed]));
}

/// The fit of the open options, as an unrouted quote of each quoted input.
async function unroutedEach(
  parsed: Parsed,
  quoted: QuotedInput[],
  fill: { context: CommandContext; service: CommandService; feePayer: string },
  unmatched: string
): Promise<ReadonlyMap<string, Quote>> {
  const fit = await fitOf(parsed, fill.context, fill.service, fill.feePayer);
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

/// Whether the wallet reads the quotes: the top command holds every value but its stated bounds,
/// and none of those values has a problem.
export function quotesWanted(parsed: Parsed, context: CommandContext): boolean {
  const quoted = new Set(quotedInputs(parsed).map((one) => one.option.slot.key));
  if (parsed.nested !== null || quoted.size === 0) return false;

  const found = checked(parsed, { ...context, quotes: NO_QUOTES });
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
  if (found.kind === "problem" && noneApplies(parsed, found.matches))
    return unroutedEach(parsed, quoted, { context, service, feePayer }, found.message);

  if (found.kind === "problem") return failedEach(quoted, found.message);

  const outcomes = await Promise.all(
    found.applied.reads.map(
      (pending): Promise<ReadOutcome> =>
        service.read(pending.body).then(
          (answer) => ({
            read: pending.read.name,
            source: sourceOf(pending),
            outputs: answer.outputs,
          }),
          (error: unknown) => ({ read: pending.read.name, error: errorText(error) })
        )
    )
  );

  const own = { definition: action.definition, service };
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
  const command = quoteKey(parsed.action, parsed.values, parsed.acting.address);
  const quoted = quotedInputs(parsed);

  try {
    return { command, inputs: await readQuotes(parsed, quoted, context, service, feePayer) };
  } catch (error) {
    return { command, inputs: failedEach(quoted, errorText(error)) };
  }
}
