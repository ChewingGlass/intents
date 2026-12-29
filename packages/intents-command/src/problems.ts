// The problems that the box finds before it asks the service: a value that fails its type, an
// amount above what the acting address holds of a mint it sends, a stated bound that its quote
// refuses, a failed lookup of an input left out, and a required slot left empty. Each problem is
// keyed by its slot, and a nested command's by `<intent key>/<key>`.

import { parseDecimal, parseWhole } from "@intents/client/decimal";
import { slotsOf } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import { durationIn, durationUnit } from "#/model/durations";
import { type SlotStep, THEN } from "#/model/grammar";
import { type Holding, heldText } from "#/model/holdings";
import { referencedInput, roleOf, words } from "#/model/inputs";
import { SCOPE_LABEL_KIND } from "#/model/live";
import { namedValues, namesText } from "#/model/named-values";
import { labelsOfKind } from "#/model/offered";
import { listsEvery, namesProposal, takesVerb } from "#/model/proposals";
import {
  amountHolding,
  amountMint,
  type Choice,
  chainedAmount,
  choicesFor,
  knownMints,
  namesAddress,
  outputsNamed,
  refusesMultisigAccount,
  resolvedValue,
  type SlotContext,
} from "./choices";
import type { CommandContext } from "./context";
import { lookupFor, lookupReads, unboundLookupInputs } from "./lookups";
import { membershipProblem } from "./membership";
import { receivesAt, sendsMint, spendsAmount } from "./outflows";
import { parallelProblems } from "./parallel-lists";
import type { Parsed, Role } from "./parse";
import { typedRefusals } from "./probes";
import { proposalVerb } from "./proposal-verb";
import { type Quote, type QuoteState, quotedOptions, quoteFor, quoteKey } from "./quotes";
import { storeProblem } from "./stored-commands";

export interface Checked {
  problems: Record<string, string>;
  /// The keys of the required slots that hold nothing yet.
  missing: string[];
}

/// Metaplex stores at most 200 characters of a metadata URI.
const METADATA_URI_LENGTH = 200;
const METADATA_KIND = "metadata";

/// `amount` in base units of `decimals`, rounded down, or null when it is not a decimal.
export function baseUnits(amount: string, decimals: number): bigint | null {
  const parsed = parseDecimal(amount);
  if (parsed.kind !== "valid") return null;

  return (
    BigInt(parsed.whole) * 10n ** BigInt(decimals) +
    BigInt(parsed.fraction.padEnd(decimals, "0").slice(0, decimals) || "0")
  );
}

/// Why `all` counts no holding: the lookup that names the mint is loading or failed, or the acting
/// address holds none of it. A lookup whose inputs the command does not hold yet is no problem yet.
function allProblem(held: Holding | undefined, step: SlotStep, slot: SlotContext): string | null {
  if (held !== undefined) return null;

  const reads = lookupReads(slot.action).map((read) => words(read.name));
  const lookup = reads.length === 0 ? undefined : lookupFor(slot);
  const unbound = unboundLookupInputs(slot.action, slot.values).length > 0;
  switch (lookup?.kind) {
    case "loading":
      return unbound ? null : `all waits for the ${reads.join(" and ")} lookup`;
    case "failed":
      return lookup.message;
    case "found":
    case undefined:
      return unheldProblem(step, slot) ?? "all needs a held token";
  }
}

/// A sent amount of a mint that a lookup found and the acting address does not hold, such as the
/// shares of a vault, names the mint.
function unheldProblem(step: SlotStep, slot: SlotContext): string | null {
  const { unit } = step.type;
  const fromLookup = unit !== null && "mint" in unit && referencedInput(unit.mint) === null;
  const mint = fromLookup ? amountMint(step, slot) : undefined;
  if (mint === undefined) return null;

  const name = labelsOfKind(slot.context.offered, "mint").get(mint) ?? short(mint);
  return `you hold no ${name}`;
}

/// Whether an amount names what an earlier intent adds while its mint's word names no token. The
/// mint's own slot then states the problem.
function awaitsMint(step: SlotStep, typed: string, slot: SlotContext): boolean {
  const mint = amountMint(step, slot);
  return mint !== undefined && !isAddress(mint) && outputsNamed(typed, slot).length > 0;
}

/// An amount that names what an earlier intent adds, when the amount counts another mint.
function chainedMintProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const [output] = outputsNamed(typed, slot);
  const wanted = amountMint(step, slot);
  const given = output?.mint ?? null;
  if (output === undefined || given === null || wanted === undefined || given === wanted)
    return null;

  const names = labelsOfKind(slot.context.offered, "mint");
  const held = (mint: string) => slot.acting.holdings.find((holding) => holding.mint === mint);
  const name = (mint: string) => held(mint)?.symbol ?? names.get(mint) ?? short(mint);
  return `step ${output.from.intent + 1} gives ${name(given)}, not ${name(wanted)}`;
}

function amountProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  if (chainedAmount(step, typed, slot) !== undefined) return null;

  const spends = spendsAmount(slot.action, step.key);
  if (spends && awaitsMint(step, typed, slot)) return null;

  const chained = spends ? chainedMintProblem(step, typed, slot) : null;
  if (chained !== null) return chained;

  const held = amountHolding(step, slot);
  if (typed.toLowerCase() === "all")
    return spends ? allProblem(held, step, slot) : "all is only for an amount that you send";
  if (parseDecimal(typed).kind !== "valid")
    return spends
      ? "an amount is a number, such as 1.5, or all"
      : "an amount is a number, such as 1.5";
  if (!spends) return null;
  if (held === undefined) return unheldProblem(step, slot);

  const wanted = baseUnits(typed, held.decimals);
  return wanted !== null && wanted > BigInt(held.units)
    ? `more than the ${heldText(held)} ${held.symbol} held`
    : null;
}

/// A mint that an outflow sends must be one the acting address holds. Any other mint may be any
/// token or address.
function mintProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const known = knownMints(slot, step.type.labelKind);
  if (!namesAddress(known, typed)) return `${typed} is not a known token or mint`;
  if (!sendsMint(slot.action, step.key)) return null;

  const held = slot.acting.holdings.some((holding) => holding.mint === resolvedValue(known, typed));
  return held ? null : `you hold no ${typed}`;
}

/// A token's name where an address goes is most often the unit of the amount before it, which the
/// command does not take.
function addressProblem(step: SlotStep, typed: string, slot: SlotContext): string {
  const contacts = step.type.labelKind === null;
  if (namesAddress(knownMints(slot, "mint"), typed))
    return `${typed} is a token, and this slot takes ${contacts ? "a contact or an address" : "an address"}`;

  return contacts
    ? `${typed} is not a contact or an address`
    : `${typed} is not an address or a known ${step.label.toLowerCase()}`;
}

/// Why the verb cannot act on the proposal of an index, when the wallet read the multisig's open
/// proposals. An index before the start of the list is no problem.
function proposalProblem(step: SlotStep, index: string, slot: SlotContext): string | null {
  const { multisig } = slot.acting;
  if (multisig === undefined || !namesProposal(step.type)) return null;

  const { verb: words } = slot.action.phrase;
  const verb = proposalVerb(slot.action, slot.context.offered);
  const proposal = multisig.proposals.find((one) => one.index === index);
  if (proposal !== undefined)
    return takesVerb(proposal, verb) ? null : `you cannot ${words} #${index} now`;

  const before = BigInt(index) < BigInt(multisig.firstListedIndex ?? "0");
  return before || !listsEvery(verb) ? null : `no open proposal has the number ${index}`;
}

function integerProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const unit = durationUnit(step.type.labelKind);
  const duration = unit === null ? null : durationIn(typed, unit);
  if (unit !== null && duration === null)
    return `a time in whole ${unit}, such as 3 days, 2 hours or 90 seconds`;

  const value = duration?.toString() ?? resolvedValue(choicesFor(step, slot), typed);
  const whole = parseWhole(value);
  if (whole.kind !== "valid") return "a whole number";

  const bits = Number(step.type.base.slice(1));
  return BigInt(whole.text) >= 2n ** BigInt(bits)
    ? `at most ${2n ** BigInt(bits) - 1n}`
    : proposalProblem(step, whole.text, slot);
}

/// A problem names the values of a slot only when they are this few.
const MAX_NAMED_IN_PROBLEM = 5;

/// A text slot takes one word, so a name of two words without quotes moves each later value on. A
/// URL slot that holds a plain word then says how to keep the name whole.
function stringProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const fixed = namedValues(step.type.labelKind, slot.context.offered);
  if (fixed.length > 0)
    return fixed.some((one) => one.value === resolvedValue(choicesFor(step, slot), typed))
      ? null
      : fixed.length > MAX_NAMED_IN_PROBLEM
        ? `${typed} is not in the list`
        : `${typed} is not one of ${namesText(fixed)}`;
  if (step.type.labelKind !== METADATA_KIND) return null;

  if (!/^https?:\/\/\S+$/.test(typed)) {
    const texts = slot.action.phrase.steps.filter(
      (other) => other.kind === "slot" && other.type.kind === "string" && other.key !== step.key
    );
    const shifted = texts.length > 0 && /^[\w-]+$/.test(typed);
    const advice = shifted ? `. Put a name of several words in quotes, as "Glass Coin"` : "";
    return `a URL, such as https://example.com/token.json${advice}`;
  }

  return typed.length > METADATA_URI_LENGTH ? `at most ${METADATA_URI_LENGTH} characters` : null;
}

/// A multisig's account in a slot that receives funds. It names the vault when the wallet read it.
function multisigAccountProblem(typed: string, address: string, slot: SlotContext): string | null {
  const { wallet } = slot.context;
  const labelled = wallet.book.find(
    (entry) => entry.kind === SCOPE_LABEL_KIND && entry.address === address
  );
  const followed = wallet.multisigs.find((multisig) => multisig.address === address);
  if (labelled === undefined && followed === undefined) return null;

  const vault = followed === undefined ? "" : ` Its vault is ${followed.vault}.`;
  return `${typed} is a multisig account, which cannot receive funds.${vault}`.trim();
}

function addressValueProblem(
  step: SlotStep,
  typed: string,
  slot: SlotContext,
  choices: Choice[]
): string | null {
  if (!namesAddress(choices, typed)) return addressProblem(step, typed, slot);

  const address = resolvedValue(choices, typed);
  if (receivesAt(slot.action, step.key) && address === slot.acting.address)
    return `${typed} is the sender`;

  const account = refusesMultisigAccount(slot.action, step)
    ? multisigAccountProblem(typed, address, slot)
    : null;
  return account ?? membershipProblem(step, typed, address, slot);
}

/// What is wrong with one value of a slot, or null.
function oneProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const choices = choicesFor(step, slot);

  switch (step.type.kind) {
    case "mint":
      return mintProblem(step, typed, slot);
    case "address":
      return addressValueProblem(step, typed, slot, choices);
    case "amount":
      return amountProblem(step, typed, slot);
    case "integer":
      return integerProblem(step, typed, slot);
    case "bool":
      return /^(yes|no)$/i.test(typed) ? null : "yes or no";
    case "string":
      return stringProblem(step, typed, slot);
    case "implementation":
      return choices.some((choice) => choice.value === resolvedValue(choices, typed))
        ? null
        : `${typed} does not run it`;
    case "intent":
      return null;
  }
}

/// What is wrong with a slot's typed value, or with the first wrong value of a list, or null.
export function valueProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const parts = step.type.list ? typed.split(",").map((part) => part.trim()) : [typed];
  const problems = parts.filter((part) => part !== "").map((part) => oneProblem(step, part, slot));
  return problems.find((problem) => problem !== null) ?? null;
}

/// A reason and the advice after it, each one sentence, whether or not the reason ends with a period.
const sentences = (reason: string, advice: string) =>
  `${reason.trim().replace(/\.$/, "")}. ${advice}`;

function boundProblem(typed: string, quote: Extract<Quote, { kind: "quoted" }>): string | null {
  const decimals = quote.decimals ?? 0;
  const stated = baseUnits(typed, decimals);
  const quoted = baseUnits(quote.text, decimals);
  if (stated === null || quoted === null) return null;

  switch (quote.bound) {
    case "minimum":
      return stated > quoted ? `above the quote of ${quote.text}` : null;
    case "maximum":
      return stated < quoted ? `below the quote of ${quote.text}` : null;
    case "unordered":
      return null;
  }
}

/// A failed, unrouted or outdated quote is a problem only while the input is empty, because a value
/// that the person states needs no quote.
function quoteProblem(typed: string, quote: QuoteState | undefined, words: string): string | null {
  switch (quote?.kind) {
    case undefined:
      return null;
    case "outdated":
      return typed === "" ? "the quote is out of date. A new quote is loading" : null;
    case "failed":
      return typed === ""
        ? sentences(`No quote: ${quote.message}`, `Enter ${words} yourself`)
        : null;
    case "unrouted":
      return typed === "" ? quote.message : null;
    case "quoted":
      return typed === "" ? null : boundProblem(typed, quote);
  }
}

function quoteProblems(parsed: Parsed, context: CommandContext): [string, string][] {
  const { action } = parsed;
  if (action === null) return [];

  const command = quoteKey(action, parsed.values, parsed.acting);
  return quotedOptions(action).flatMap((option) => {
    const { key } = option.slot;
    const quote = quoteFor(context.quotes, key, command);
    const problem = quoteProblem(parsed.values[key] ?? "", quote, option.words.join(" "));
    const about = quote?.kind === "unrouted" ? quote.key : key;
    return problem === null ? [] : [[about, problem]];
  });
}

/// A failed lookup is a problem of each lookup input that the command leaves out, because the person
/// must then state it.
function lookupProblems(parsed: Parsed, context: CommandContext): [string, string][] {
  const { action } = parsed;
  if (action === null) return [];

  const lookup = lookupFor({ context, action, values: parsed.values, acting: parsed.acting });
  if (lookup.kind !== "failed") return [];

  return action.phrase.options.flatMap((option): [string, string][] => {
    const { key } = option.slot;
    const input = action.definition.inputs.find((entry) => entry.name === key);
    const open = input !== undefined && roleOf(input).kind === "lookup" && !parsed.values[key];
    const advice = `Enter ${option.words.join(" ")} yourself`;
    return open ? [[key, sentences(`No lookup: ${lookup.message}`, advice)]] : [];
  });
}

function prefixedChecks(checked: Checked, key: string): Checked {
  return {
    problems: Object.fromEntries(
      Object.entries(checked.problems).map(([inner, problem]) => [`${key}/${inner}`, problem])
    ),
    missing: checked.missing.map((inner) => `${key}/${inner}`),
  };
}

function slotChecks(parsed: Parsed, context: CommandContext): Checked {
  const { action } = parsed;
  if (action === null) return { problems: {}, missing: [] };

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const typed = slotsOf(action).flatMap((step) => {
    const value = parsed.values[step.key] ?? "";
    const problem = value === "" ? null : valueProblem(step, value, slot);
    return problem === null ? [] : [[step.key, problem] as const];
  });
  const required = action.phrase.steps.flatMap((step) =>
    step.kind === "slot" && step.type.kind !== "intent" && step.optional !== true ? [step.key] : []
  );
  const requiredOptions = action.phrase.options
    .filter((option) => option.required)
    .map((option) => option.slot.key);
  const missing = [...required, ...requiredOptions].filter(
    (key) => (parsed.values[key] ?? "") === ""
  );
  const intent = action.phrase.steps.find(
    (step) => step.kind === "slot" && step.type.kind === "intent"
  );
  const inner =
    parsed.nested === null
      ? null
      : prefixedChecks(slotChecks(parsed.nested.parsed, context), parsed.nested.key);
  const innerAction = parsed.nested?.parsed.action ?? null;
  const unstorable =
    parsed.nested === null || innerAction === null ? null : storeProblem(innerAction);
  const stored =
    parsed.nested === null || unstorable === null ? {} : { [parsed.nested.key]: unstorable };
  const intentMissing = intent?.kind === "slot" && innerAction === null ? [intent.key] : [];

  return {
    problems: {
      ...parallelProblems(action, parsed.values),
      ...Object.fromEntries(typed),
      ...inner?.problems,
      ...stored,
    },
    missing: [...missing, ...intentMissing, ...(inner?.missing ?? [])],
  };
}

/// The key of the problem of the words that fill no slot.
export const EXTRA = "@extra";

const LISTED_OPTIONS = 4;

/// The command that the last words belong to: the innermost one, which takes the rest of the text.
const lastCommand = (parsed: Parsed): Parsed =>
  parsed.nested === null || parsed.nested.parsed.action === null
    ? parsed
    : lastCommand(parsed.nested.parsed);

/// Says which words the command does not take, and the words that start what it can still take.
function extraProblem(extras: string[], parsed: Parsed): string {
  const { action, values } = lastCommand(parsed);
  const unset = (action?.phrase.options ?? [])
    .filter((option) => !(option.slot.key in values))
    .map((option) => option.words.join(" "));
  const starts = unset.slice(0, LISTED_OPTIONS).join(", ");
  const others = unset.length > LISTED_OPTIONS ? " and others" : "";
  const advice = starts === "" ? "Remove it" : `Remove it, or add an option: ${starts}${others}`;

  return `"${extras.join(" ")}" is no part of this command. ${advice}`;
}

/// The words that fill no slot. The plan would leave them out, so a command with one cannot sign.
/// A run of them at the end that starts an option's words, or a wallet's `then`, is still being
/// typed: it is missing, not a problem.
function extraChecks(parsed: Parsed): Checked {
  const { roles } = parsed;
  const { action } = lastCommand(parsed);
  if (action === null) return { problems: {}, missing: [] };

  const runStart = roles.map((role) => role.kind !== "extra").lastIndexOf(true) + 1;
  const extraWord = (role: Role) => (role.kind === "extra" ? [role.word] : []);
  const run = roles.slice(runStart).flatMap(extraWord).join(" ").toLowerCase();
  const starts = [
    ...action.phrase.options.map((option) => option.words.join(" ")),
    ...(parsed.acting.scope === "wallet" ? [THEN] : []),
  ];
  const typing = run !== "" && starts.some((start) => start.startsWith(run));
  const extras = (typing ? roles.slice(0, runStart) : roles).flatMap(extraWord);

  return {
    problems: extras.length === 0 ? {} : { [EXTRA]: extraProblem(extras, parsed) },
    missing: typing ? [EXTRA] : [],
  };
}

/// A unit word that names another mint than the one that its amount takes.
function unitProblems(parsed: Parsed, context: CommandContext): Record<string, string> {
  const { action } = parsed;
  if (action === null) return {};

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const known = knownMints(slot, "mint");
  const wrong = parsed.roles.flatMap((role) => {
    if (role.kind !== "unit") return [];

    const step = action.phrase.steps.find((one) => one.kind === "slot" && one.key === role.key);
    const unit = step?.kind === "slot" ? step.type.unit : null;
    const mint = unit !== null && "mint" in unit ? unit.mint : null;
    if (mint === null || resolvedValue(known, role.word) === mint) return [];

    const name = known.find((choice) => choice.value === mint)?.label ?? short(mint);
    return [[role.key, `the amount is in ${name}, not ${role.word}`] as const];
  });

  return Object.fromEntries(wrong);
}

export function checked(parsed: Parsed, context: CommandContext): Checked {
  const { nested } = parsed;
  const slots = slotChecks(parsed, context);
  const extras = extraChecks(parsed);
  const readProblems = Object.fromEntries([
    ...lookupProblems(parsed, context),
    ...(nested === null
      ? quoteProblems(parsed, context)
      : quoteProblems(nested.parsed, context).map(([key, message]) => [
          `${nested.key}/${key}`,
          message,
        ])),
  ]);

  const refused = Object.fromEntries(
    typedRefusals(parsed, context).map((refusal) => [refusal.input, refusal.message])
  );

  return {
    problems: {
      ...readProblems,
      ...refused,
      ...extras.problems,
      ...unitProblems(parsed, context),
      ...slots.problems,
    },
    missing: [...slots.missing, ...extras.missing],
  };
}

export function isComplete(result: Checked): boolean {
  return result.missing.length === 0 && Object.keys(result.problems).length === 0;
}
