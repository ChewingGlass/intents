// What the box offers for the word under the caret: a header that names the slot, the suggestions
// for it, the ghost text after the caret, and what Tab writes. An accepted value carries the filler
// words after it, and the ghost shows them in the template. A list value carries none, so a comma
// can add the next value. Tab after a whole list value writes the filler words.

import {
  type Action,
  actionsIn,
  implementationName,
  organizationOf,
  sharingVerb,
  slotsOf,
  spokenVerb,
} from "#/model/actions";
import {
  type OptionStep,
  OWN_SCOPE_FALLBACK,
  type ScopeKind,
  type SlotStep,
  type Step,
  THEN,
  VIA,
} from "#/model/grammar";
import { heldText } from "#/model/holdings";
import { namedValues } from "#/model/named-values";
import type { SlotKind } from "#/model/slot-type";
import { amountHolding, type Choice, choicesFor, type SlotContext } from "./choices";
import { type Acting, type CommandContext, topActing } from "./context";
import { type PendingInput, pendingInputs } from "./fill/pending-inputs";
import { fittingChoices } from "./membership";
import { spendsAmount } from "./outflows";
import {
  optionAt,
  type Parsed,
  parseAsAction,
  parseIn,
  type Role,
  readsBack,
  typedKey,
  untypedTail,
} from "./parse";
import { rowRefusal } from "./probes";
import { valueProblem } from "./problems";
import { type Quote, quotedWords, quoteFor, quoteKey, quoteLabel } from "./quotes";
import { rankedActions } from "./rank";
import { rowReadRefusal } from "./row-reads";
import { proposedCommands, storable, typedStoreProblem } from "./stored-commands";
import { emptyTemplateOf, fillersFrom, placeholder, templateOf } from "./template";
import { firstStep } from "./then";
import { type CaretWord, caretWord, quoted, type Word, wordsOf } from "./words";

export interface Suggestion {
  id: string;
  /** The text that replaces the caret word: the value, the filler words after it, and a space. A
   * list slot's row holds the value alone. */
  insert: string;
  /** The value alone, whose rest the ghost shows after the caret. */
  word: string;
  label: string;
  detail: string;
  /// The mint that the row names, for a slot that takes a token, so the list shows its image.
  mint?: string;
}

export interface Header {
  label: string;
  hint: string;
}

export interface Hint {
  header: Header | null;
  items: Suggestion[];
  /** The range that an accepted suggestion or Tab replaces. */
  start: number;
  end: number;
  /** What Tab writes over the range with no row highlighted, or null when it writes nothing. */
  tab: string | null;
  /** The rest of the caret word, from the first suggestion. */
  completion: string;
  /** The template after it, such as ` to <to>`. */
  rest: string;
  /** The caret word's role, which the slot chips mark. */
  active: Role | null;
  /** The inputs that a read has not filled yet, which the list shows above the rows. No row picks
   * them. */
  pending: PendingInput[];
}

type Hinted = Omit<Hint, "start" | "end">;

const LIMIT = 40;
const OPTIONS = "[options]";

/// The options that the ghost's "[options]" stands for. The own scope is filled already, so it is
/// no option that the person adds.
const addable = (options: readonly OptionStep[]) =>
  options.filter((option) => option.fallback !== OWN_SCOPE_FALLBACK);
const COMPLETE: Header = { label: "Complete", hint: "nothing more to type" };
const CHAINS: Header = { label: "Complete", hint: "or type then to add another step" };
const NEXT_STEP: Suggestion = {
  id: "then",
  insert: `${THEN} `,
  word: THEN,
  label: THEN,
  detail: "add another step",
};
/// Writes nothing, so the command ends without options and the list closes.
const LEAVE_OUT: Suggestion = {
  id: "options-none",
  insert: "",
  word: "",
  label: "none",
  detail: "skip the options",
};

const startsWith = (text: string, typed: string) =>
  text.toLowerCase().startsWith(typed.toLowerCase());

/// Whether a name, or any word of it, starts with what the caret word holds.
const offers = (typed: string, ...names: string[]) =>
  names.some(
    (name) => startsWith(name, typed) || name.split(/\s+/).some((part) => startsWith(part, typed))
  );

const STARTS_NUMBER = /^[\d.]/;

/// The choices that the caret word starts: an exact one first, so Tab keeps a number typed whole,
/// then those whose whole name starts with it, then those with a later word that does. A row never
/// completes a typed amount, because its number is not what the person means. Words find such a
/// row, such as "half".
function choicesOffered(step: SlotStep, choices: Choice[], typed: string): Choice[] {
  const names = (choice: Choice) =>
    [choice.key, choice.label, ...choice.names].filter(
      (name) => typed === "" || step.type.kind !== "amount" || !STARTS_NUMBER.test(name)
    );
  const exact = (choice: Choice) =>
    names(choice).some((name) => name.toLowerCase() === typed.toLowerCase());
  const prefix = (choice: Choice) => names(choice).some((name) => startsWith(name, typed));
  const offered = choices.filter((choice) => offers(typed, ...names(choice)));
  const rank = (choice: Choice) => (exact(choice) ? 0 : prefix(choice) ? 1 : 2);

  return [0, 1, 2].flatMap((at) => offered.filter((choice) => rank(choice) === at));
}

/// A row's id. Two earlier steps can add an output of one name, so the value alone is not unique.
const choiceId = (step: SlotStep, choice: Choice) => `${step.key}-${choice.label}-${choice.value}`;

const joined = (...parts: string[]) => `${parts.filter((part) => part !== "").join(" ")} `;

function completionOf(items: Suggestion[], typed: string): string {
  const top = items[0]?.word ?? "";
  return typed !== "" && top.length > typed.length && startsWith(top, typed)
    ? top.slice(typed.length)
    : "";
}

/// Joins the template after the caret. It starts with a space after typed text or a completion.
function restOf(spaced: boolean, parts: string[]): string {
  const text = parts.filter((part) => part !== "").join(" ");
  return text === "" ? "" : spaced ? ` ${text}` : text;
}

/// The caret word as Tab leaves it: a quote that is still open is closed.
const closed = (raw: string, caret: CaretWord) =>
  raw.includes('"') ? quoted(caret.word.value) : raw;

/// An amount that the action sends takes `all`, and its header names what the acting address holds
/// of its mint. A slot of a label kind that knows no entry says so, such as an unstake
/// when the vault holds no stake account.
function headerOf(step: SlotStep, slot: SlotContext): Header {
  const amount = step.type.kind === "amount";
  const hint =
    amount && !spendsAmount(slot.action, step.key) ? SENT_NOWHERE_HINT : listedHint(step, slot);
  if (knowsNone(step, slot))
    return { label: step.label, hint: `${hint}. No ${step.label.toLowerCase()} is known here` };

  const spent = amount && spendsAmount(slot.action, step.key);
  const holding = spent ? amountHolding(step, slot) : undefined;
  if (holding === undefined) return { label: step.label, hint };

  return {
    label: step.label,
    hint: `${hint}. ${heldText(holding)} ${holding.symbol} held`,
  };
}

const SENT_NOWHERE_HINT = "a number";

/// The hint of a slot whose values the page lists, such as the registry's publishers, which the
/// grammar cannot name because it does not read the page's lists.
function listedHint(step: SlotStep, slot: SlotContext): string {
  if (!closedSet(step, slot) || namedValues(step.type.labelKind).length > 0) return step.hint;

  return step.type.list ? "one from the list, or several separated by commas" : "one from the list";
}

/// An address of a label kind, or a mint of another kind than a plain mint, such as a position.
const knowsNone = (step: SlotStep, slot: SlotContext) => {
  const { kind, labelKind } = step.type;
  const labelled =
    (kind === "address" && labelKind !== null) ||
    (kind === "mint" && labelKind !== null && labelKind !== "mint");
  return labelled && choicesFor(step, slot).length === 0;
};

/// The slot the caret fills: the next one, or else the first earlier one left empty, with the
/// filler words before it that the command does not hold yet and the ones after it.
function slotAt(steps: Step[], parsed: Parsed) {
  const later = steps.findIndex((step, index) => index >= parsed.next && step.kind === "slot");
  const index =
    later !== -1
      ? later
      : steps.findIndex((step) => step.kind === "slot" && (parsed.values[step.key] ?? "") === "");
  const step = steps[index];
  if (step?.kind !== "slot") return null;

  const runStart = steps
    .slice(0, index)
    .map((before) => before.kind === "slot")
    .lastIndexOf(true);
  return {
    step,
    index,
    lead: fillersFrom(steps, later === -1 ? runStart + 1 : parsed.next),
    trail: later === -1 ? [] : fillersFrom(steps, index + 1),
  };
}

type SlotHere = NonNullable<ReturnType<typeof slotAt>>;

/// The name as it is typed when the parse reads it back as the choice `key`, else quoted.
const unquoted = (name: string, key: string, choices: Choice[]) =>
  readsBack(name, key, choices) ? name : quoted(name);

/// The values that a list slot holds, which the list under the bar does not offer again. `held` adds
/// the value that the caret word ends.
function listedValues(step: SlotStep, slot: SlotContext, held: Parsed["values"]): string[] {
  if (!step.type.list) return [];

  return [slot.values[step.key], held[step.key]].flatMap((value) => (value ?? "").split(","));
}

/// A row's text. A list value ends at the caret, so a comma can add the next value. Any other
/// value carries the filler words after it and a space.
const rowInsert = (step: SlotStep, lead: string[], value: string, trail: string[]) =>
  step.type.list ? [...lead, value].join(" ") : joined(...lead, value, ...trail);

function suggestionsOf(
  slot: SlotHere | { step: SlotStep; lead: string[]; trail: string[] },
  typed: string,
  context: SlotContext,
  held: Parsed["values"]
): Suggestion[] {
  const lowercase = typed !== "" && typed === typed.toLowerCase();
  const listed = listedValues(slot.step, context, held);

  const choices = fittingChoices(slot.step, choicesFor(slot.step, context), context);
  const parsed: Parsed = { ...context, nested: null, roles: [], next: 0 };
  const unlisted = choices.filter((choice) => !listed.includes(choice.key));
  const rows = choicesOffered(slot.step, unlisted, typed).map((choice) => {
    const word = lowercase && choice.exact !== true ? choice.key.toLowerCase() : choice.key;
    const refusal =
      rowRefusal(parsed, context.context, slot.step, choice.key) ??
      rowReadRefusal(parsed, context.context, slot.step, choice.key);
    return {
      id: choiceId(slot.step, choice),
      insert: rowInsert(slot.step, slot.lead, unquoted(word, choice.key, choices), slot.trail),
      word,
      label: choice.label,
      detail: refusal === null ? choice.detail : refusal,
      refused: refusal !== null,
      ...(slot.step.type.kind === "mint" ? { mint: choice.value } : {}),
    };
  });

  // A row whose probe the service refused goes last, so Tab writes one that can work.
  return [...rows.filter((row) => !row.refused), ...rows.filter((row) => row.refused)].map(
    ({ refused: _, ...row }) => row
  );
}

/// The filler words from the one that the caret word starts, or none. The person can skip a filler
/// word, so "stake 1 with" goes on from "with" although "sol" comes before it.
function typedLead(lead: string[], typed: string): string[] {
  const from = typed === "" ? -1 : lead.findIndex((word) => startsWith(word, typed));
  return from === -1 ? [] : lead.slice(from);
}

/// The ghost: the template from the slot when the caret word is empty, the rest of a filler word
/// being typed, or else the rest of the first suggestion.
function ghostOf(caret: CaretWord, at: SlotHere, items: Suggestion[], after: string[]) {
  const slot = placeholder(at.step.label);
  if (caret.typed === "") return { completion: "", parts: [...at.lead, slot, ...after] };

  const [first, ...lead] = typedLead(at.lead, caret.typed);
  if (first !== undefined)
    return { completion: first.slice(caret.typed.length), parts: [...lead, slot, ...after] };

  return { completion: completionOf(items, caret.typed), parts: after };
}

/// The filler words of a tail without those that the text after the caret holds.
function untypedFillers(fillers: string[], caret: CaretWord): string[] {
  const after = caret.typed === "" ? [caret.word.value, ...caret.later] : caret.later;
  const later = new Set(after.map((word) => word.toLowerCase()));
  return fillers.filter((word) => !later.has(word.toLowerCase()));
}

/// Whether the service found several implementations and the command picks none.
function viaPending(slot: SlotContext, parsed: Parsed): boolean {
  const matched = slot.context.matches.get(slot.action.id) ?? [];
  return matched.length > 1 && (parsed.values[VIA] ?? "") === "";
}

/// The list slot that the caret word adds a value to after a comma, as the parse reads it. With
/// `ended`, it is also the list slot whose value of several words the caret word ends.
function listAddedTo(parsed: Parsed, caret: CaretWord, ended: boolean): SlotStep | null {
  const role = parsed.roles[caret.index];
  const previous = parsed.roles[caret.index - 1];
  const continues = caret.word.commaBefore || ended;
  if (!continues || role?.kind !== "slot" || previous?.kind !== "slot") return null;
  if (role.key !== previous.key) return null;

  const { steps, options } = parsed.action?.phrase ?? { steps: [], options: [] };
  const slots = [
    ...steps.flatMap((step) => (step.kind === "slot" ? [step] : [])),
    ...options.map((option) => option.slot),
  ];
  return slots.find((slot) => slot.key === role.key && slot.type.list) ?? null;
}

/// A slot that the person chose, such as by its chip, with the filler words that follow it.
function chosenSlot(steps: Step[], key: string | null) {
  const index = steps.findIndex((step) => step.kind === "slot" && step.key === key);
  const step = steps[index];
  if (step?.kind !== "slot") return null;

  return { step, index, lead: [], trail: fillersFrom(steps, index + 1) };
}

/// The slot kinds whose values the person picks from the list. Tab writes no partial word there.
const PICKED_KINDS: ReadonlySet<SlotKind> = new Set(["mint", "implementation", "bool"]);

/// Whether the slot takes only the values of a closed set, such as the registry's publishers. Text
/// that names none of them is no value of it.
export const closedSet = (step: SlotStep, slot: SlotContext): boolean =>
  step.type.kind === "string" && namedValues(step.type.labelKind, slot.context.offered).length > 0;

/// What Tab writes in a slot with no row chosen. In an empty word it writes the filler words before
/// the slot only when no row offers a value, because the first row writes them with its value.
function slotTab(
  caret: CaretWord,
  raw: string,
  at: SlotHere,
  items: Suggestion[],
  typing: string[],
  slot: SlotContext
): string | null {
  if (typing.length > 0) return joined(...typing);
  if (caret.typed === "")
    return items.length === 0 && at.lead.length > 0 ? joined(...at.lead) : null;

  const picked = PICKED_KINDS.has(at.step.type.kind) || closedSet(at.step, slot);
  return items[0]?.insert ?? (picked ? null : joined(...at.lead, closed(raw, caret), ...at.trail));
}

function slotHint(
  caret: CaretWord,
  raw: string,
  parsed: Parsed,
  slot: SlotContext,
  chosen: string | null,
  held: Parsed["values"]
): Hinted {
  const { steps, options } = slot.action.phrase;
  const at = chosenSlot(steps, chosen) ?? slotAt(steps, parsed);
  const unset = options.filter((option) => !(option.slot.key in parsed.values));
  if (at === null)
    return optionsHint(caret, raw, unset, {
      via: viaPending(slot, parsed),
      chains:
        slot.context.scope.kind === "wallet" &&
        slot.acting.stored !== true &&
        !unset.some((option) => option.required === true),
      fillers: untypedFillers(fillersFrom(steps, parsed.next), caret),
      quoted: quoteRows(slot, unset, caret.typed),
      waiting: waitingFor(pendingInputs(parsed, slot.context), unset, caret.typed),
      fitting: slot.context.fits,
    });

  const typing = typedLead(at.lead, caret.typed);
  const offered =
    typing.length > 0
      ? suggestionsOf({ ...at, lead: typing }, "", slot, held)
      : suggestionsOf(at, caret.typed, slot, held);
  const last =
    !steps.slice(at.index + 1).some((step) => step.kind === "slot") &&
    !unset.some((option) => option.required === true);
  const said = caret.typed.toLowerCase();
  const typedWhole = (item: Suggestion) => said !== "" && item.word.toLowerCase() === said;
  const named = choicesFor(at.step, slot).some((choice) =>
    [choice.key, ...choice.names].some((name) => name.toLowerCase() === said)
  );
  // The last value, typed whole, completes the command, so its row would only repeat it.
  const items = last ? offered.filter((item) => !typedWhole(item)) : offered;
  const complete = last && said !== "" && named && items.length === 0;
  const later = emptyTemplateOf(steps.slice(at.index + 1), slot.values);
  const after = [...later, ...optionsGhost(addable(unset))];
  const ghost = ghostOf(caret, at, items, after);

  return {
    header: complete ? COMPLETE : headerOf(at.step, slot),
    items,
    tab: slotTab(caret, raw, at, items, typing, slot),
    completion: ghost.completion,
    rest: restOf(caret.typed !== "", ghost.parts),
    active: { kind: "slot", key: at.step.key },
    pending: [],
  };
}

/// The quote of an option, when it was read for the command as it stands.
function freshQuote(slot: SlotContext, key: string): Extract<Quote, { kind: "quoted" }> | null {
  const command = quoteKey(slot.action, slot.values, slot.acting);
  const quote = quoteFor(slot.context.quotes, key, command);
  return quote?.kind === "quoted" ? quote : null;
}

/// A row for each unset bound that its quote suggests, with the option's words and the value.
function quoteRows(slot: SlotContext, unset: OptionStep[], typed: string): Suggestion[] {
  return unset.flatMap((option) => {
    const quote = freshQuote(slot, option.slot.key);
    const word = quote === null ? "" : quotedWords(option, quote);
    if (quote === null || !startsWith(word, typed)) return [];

    return [
      {
        id: `quote-${option.slot.key}`,
        insert: `${word} `,
        word,
        label: [...option.words, quoteLabel(quote)].join(" "),
        detail: quote.source,
      },
    ];
  });
}

/// What the options list holds besides the options: `via` comes first when the service found
/// several implementations, and else the rows that quotes suggest.
interface OptionsExtra {
  via: boolean;
  /// Whether the command can start a next step: a wallet's command that misses no option.
  chains: boolean;
  fillers: string[];
  quoted: Suggestion[];
  waiting: PendingInput[];
  fitting: CommandContext["fits"];
}

/// The ghost of the options not set yet. A bound that the command needs shows by its words, so the
/// person sees that the command is not whole.
function optionsGhost(unset: OptionStep[]): string[] {
  const needed = unset.find((option) => option.required === true);
  const others = unset.some((option) => option !== needed) ? [OPTIONS] : [];
  return needed === undefined
    ? others
    : [...needed.words, placeholder(needed.slot.label), ...others];
}

/// Once the template is whole: the options not set yet, each with what the wallet sends without it.
/// A bound that the command needs, or an option whose choices fit, comes first, so Tab writes it.
function optionsHint(
  caret: CaretWord,
  raw: string,
  unset: OptionStep[],
  { via, chains, fillers, quoted, waiting, fitting }: OptionsExtra
): Hinted {
  const first = (option: OptionStep) =>
    via ? option.slot.key === VIA : option.required === true || fitting.has(option.slot.key);
  const ordered = [...unset.filter(first), ...unset.filter((option) => !first(option))];
  const typed = caret.typed !== "";
  const options = ordered
    .map((option) => ({ option, phrase: option.words.join(" ") }))
    .filter(({ phrase }) => startsWith(phrase, caret.typed))
    .map(({ option, phrase }) => ({
      id: `option-${option.slot.key}`,
      insert: `${phrase} `,
      word: phrase,
      label: phrase,
      detail: option.fallback,
    }));
  const next = chains && !via && startsWith(THEN, caret.typed) ? [NEXT_STEP] : [];
  const listed = via ? options : [...quoted, ...options, ...next];
  const items = !typed && !via && unset.length > 0 ? [...listed, LEAVE_OUT] : listed;
  const header = via
    ? { label: "Route", hint: "more than one route can run this, so pick one with via" }
    : unset.length === 0
      ? chains
        ? CHAINS
        : COMPLETE
      : { label: "Options", hint: "each shows the value used if you skip it" };
  const pending = via ? ["via", placeholder("implementation")] : optionsGhost(addable(unset));
  // The caret word may start the next filler word of the tail. The ghost then ends that word.
  const [filler, ...more] = typedLead(fillers, caret.typed);
  const ending = filler === undefined ? null : filler.slice(caret.typed.length);

  return {
    header,
    items,
    tab: typed
      ? (items[0]?.insert ??
        (ending === null ? joined(closed(raw, caret), ...fillers) : joined(filler ?? "", ...more)))
      : via
        ? (items[0]?.insert ?? null)
        : null,
    completion: ending ?? completionOf(items, caret.typed),
    rest: restOf(typed, [...(ending === null ? fillers : more), ...(typed ? [] : pending)]),
    active: null,
    pending: via ? [] : waiting,
  };
}

/// The unset options whose read has not answered and whose words start with what the caret word holds.
function waitingFor(inputs: PendingInput[], unset: OptionStep[], typed: string): PendingInput[] {
  return inputs.filter(
    (input) =>
      unset.some((option) => option.slot.key === input.key) && startsWith(input.label, typed)
  );
}

/// The quote's row in an option's value, first whatever the caret word holds, so the person sees it
/// whenever the caret is in the slot. Tab writes it only over a word that starts it, never over a number.
function quoteValueRow(option: OptionStep, slot: SlotContext, typed: string) {
  const quote = freshQuote(slot, option.slot.key);
  if (quote === null) return null;

  const row: Suggestion = {
    id: `quote-${option.slot.key}`,
    insert: rowInsert(option.slot, [], quote.text, []),
    word: quote.text,
    label: quoteLabel(quote),
    detail: quote.source,
  };
  return { row, matches: !STARTS_NUMBER.test(typed) && startsWith(quote.text, typed) };
}

/// The value of an option whose words precede the caret: the choices that fit the command first,
/// then "none" for an input that may be left out, then the other choices.
function optionValueHint(
  caret: CaretWord,
  raw: string,
  option: OptionStep,
  slot: SlotContext,
  held: Parsed["values"],
  before: Parsed
): Hinted {
  const none: Choice[] =
    option.fallback === "none"
      ? [{ key: "none", names: [], label: "none", detail: "leave it out", value: "" }]
      : [];
  const listed = listedValues(option.slot, slot, held);
  const choices = choicesFor(option.slot, slot);
  const fitting = slot.context.fits.get(option.slot.key) ?? [];
  const fits = (choice: Choice) => fitting.includes(choice.key);
  const value = (choice: Choice) => typedKey(choice.key, choices) ?? quoted(choice.key);
  const unlisted = [
    ...choices.filter(fits),
    ...none,
    ...choices.filter((choice) => !fits(choice)),
  ].filter((choice) => !listed.includes(choice.key));
  const items = choicesOffered(option.slot, unlisted, caret.typed).map((choice) => ({
    id: choiceId(option.slot, choice),
    insert: none.includes(choice) ? "none " : rowInsert(option.slot, [], value(choice), []),
    word: choice.key,
    label: choice.label,
    detail: fits(choice) ? `fits · ${choice.detail}` : choice.detail,
  }));
  const typed = caret.typed !== "";
  const quote = quoteValueRow(option, slot, caret.typed);
  const offered =
    quote === null ? items : [quote.row, ...items.filter((item) => item.word !== quote.row.word)];
  const matching = quote?.matches === true ? [quote.row, ...items] : items;

  return {
    header: headerOf(option.slot, slot),
    items: offered,
    tab: typed ? (matching[0]?.insert ?? `${closed(raw, caret)} `) : null,
    completion: completionOf(matching, caret.typed),
    rest: typed ? "" : placeholder(option.slot.label),
    active: { kind: "slot", key: option.slot.key },
    pending: pendingInputs(before, slot.context).filter((input) => input.key === option.slot.key),
  };
}

/// The option whose words end just before the caret, with no value yet.
function pendingOption(before: Word[], options: OptionStep[]): OptionStep | undefined {
  return options.find(
    (option) => optionAt([option], before, before.length - option.words.length) !== undefined
  );
}

/// The longest start that every value shares.
function sharedStart(values: string[]): string {
  const [first = "", ...others] = values;
  const length = [...first].findIndex((_, at) =>
    others.some(
      (other) => other.slice(0, at + 1).toLowerCase() !== first.slice(0, at + 1).toLowerCase()
    )
  );
  return length === -1 ? first : first.slice(0, length);
}

/// The verb phrase with each slot as an ellipsis, such as "deposit … into …".
const phraseText = (action: Action) =>
  [
    action.phrase.verb,
    ...action.phrase.steps.map((step) => (step.kind === "word" ? (step.words[0] ?? "") : "…")),
  ]
    .filter((part) => part !== "")
    .join(" ");

/// A verb that two organizations publish shows each one's name, and the lower-ranked row writes it.
function verbRow(action: Action, context: CommandContext, scope: ScopeKind) {
  const spoken = spokenVerb(action, context.offered, scope);
  const shared = new Set(
    sharingVerb(action, context.offered, scope).map((one) => organizationOf(one.id))
  );
  const template = templateOf(action.phrase.steps).join(" ");
  return {
    id: `verb-${action.id}`,
    insert: joined(spoken, ...fillersFrom(action.phrase.steps, 0)),
    word: spoken,
    label: spoken,
    detail: shared.size > 1 ? `${organizationOf(action.id)} · ${template}` : template,
  };
}

/// An action that a keyword of its interface finds, such as "earn" for deposit. The row writes the
/// verb, so the command stays in the verb's words. The label shows the phrase, and no subtitle
/// repeats the keyword.
function keywordRows(
  typed: string,
  actions: Action[],
  context: CommandContext,
  scope: ScopeKind
): Suggestion[] {
  return actions.flatMap((action) => {
    const keyword = (action.definition.keywords ?? []).find((word) => offers(typed, word));
    if (keyword === undefined) return [];

    const row = verbRow(action, context, scope);
    return [{ ...row, id: `keyword-${action.id}`, label: phraseText(action), detail: "" }];
  });
}

/// Whether `text` reads as `action` with no word left over, and each value is one that its slot
/// takes. So a value of a closed set names one of its values.
function readsAs(text: string, action: Action, context: CommandContext, acting: Acting): boolean {
  const parsed = parseIn(wordsOf(text), context, acting);
  if (parsed.action?.id !== action.id || parsed.roles.some((role) => role.kind === "extra"))
    return false;

  const slot: SlotContext = { context, action, values: parsed.values, acting };
  return slotsOf(action).every((step) => {
    const typed = parsed.values[step.key] ?? "";
    return typed === "" || valueProblem(step, typed, slot) === null;
  });
}

/// Each other action of the verb that reads the command with every slot filled and leaves out only
/// its tail, such as "only allow sends to labeled addresses" for "only allow sends". The row
/// writes the tail after the caret word.
function tailRows(
  words: Word[],
  typed: string,
  raw: string,
  action: Action,
  context: CommandContext,
  acting: Acting
): Suggestion[] {
  const others = actionsIn(context.offered, acting.scope).filter(
    (other) => other.id !== action.id && other.phrase.verb === action.phrase.verb
  );

  return others.flatMap((other) => {
    const parsed = parseAsAction(other, words, context, acting);
    const tail = parsed === null ? [] : untypedTail(parsed);
    if (parsed === null || tail.length === 0 || parsed.roles.some((role) => role.kind === "extra"))
      return [];

    const slot: SlotContext = { context, action: other, values: parsed.values, acting };
    const valid = slotsOf(other).every((step) => {
      const typed = parsed.values[step.key] ?? "";
      return typed === "" || valueProblem(step, typed, slot) === null;
    });
    const filled = other.phrase.steps.every(
      (step) => step.kind === "word" || (parsed.values[step.key] ?? "") !== ""
    );
    if (!valid || !filled) return [];

    const word = [raw, ...tail].filter((part) => part !== "").join(" ");
    const label = [typed.trim(), ...tail].join(" ");
    return [{ id: `tail-${other.id}`, insert: `${word} `, word, label, detail: "" }];
  });
}

/// A whole command that starts with a keyword instead of the verb, such as "transfer 1 sol to bob".
/// The row writes the verb in the keyword's place and keeps the rest of the command, when the rest
/// reads as that action.
function keywordCommands(
  typed: string,
  actions: Action[],
  context: CommandContext,
  acting: Acting
): Suggestion[] {
  const [first = "", ...rest] = typed.trim().split(/\s+/);
  if (rest.length === 0) return [];

  return actions.flatMap((action) => {
    const keyword = (action.definition.keywords ?? []).find(
      (word) => word.toLowerCase() === first.toLowerCase()
    );
    const insert = joined(action.phrase.verb, ...rest);
    if (keyword === undefined || !readsAs(insert, action, context, acting)) return [];

    return [
      {
        id: `command-${action.id}`,
        insert,
        word: insert.trim(),
        label: insert.trim(),
        detail: templateOf(action.phrase.steps).join(" "),
      },
    ];
  });
}

/// An action that an approved implementation serves, by the implementation's name, such as
/// "kamino lend" for deposit. The row writes the verb and picks the implementation with `via`.
function implementationRows(
  typed: string,
  actions: Action[],
  context: CommandContext
): Suggestion[] {
  return actions.flatMap((action) =>
    (context.offered.implementations.get(action.id) ?? []).flatMap((implementation) => {
      const name = implementationName(implementation.id, action.id);
      if (name === "" || !offers(typed, name)) return [];

      const via = ["via", name.replaceAll(" ", "-")];
      return [
        {
          id: `implementation-${implementation.id}`,
          insert: joined(action.phrase.verb, ...via, ...fillersFrom(action.phrase.steps, 0)),
          word: action.phrase.verb,
          label: phraseText(action),
          detail: name,
        },
      ];
    })
  );
}

/// A wallet's command typed on a multisig's page, as the proposal that runs it.
function proposedRows(typed: string, context: CommandContext): Suggestion[] {
  return proposedCommands(typed, context.offered).map(({ verb, command }) => {
    const word = `${verb} ${command}`;
    return {
      id: `proposed-${command}`,
      insert: `${word} `,
      word,
      label: word,
      detail: "the members approve it first",
    };
  });
}

/// The header of the verb slot. It says why the list is empty, or why it holds only proposals.
function verbHeader(
  typed: string,
  items: Suggestion[],
  proposed: Suggestion[],
  problem: string | null
) {
  const nothing = problem ?? `no action here starts with "${typed}"`;
  const hint =
    items.length === 0
      ? nothing
      : proposed.length > 0
        ? "the multisig members vote on this first"
        : "what to do";
  return { label: "Action", hint };
}

/// The one row's text, or else the longest start of the rows when it is longer than `typed`.
function tabOf(items: Suggestion[], typed: string): string | null {
  const shared = sharedStart(items.map((item) => item.word));
  return items.length === 1
    ? (items[0]?.insert ?? null)
    : shared.length > typed.length
      ? shared
      : null;
}

/// The template of the first verb row, or nothing before a person types.
const verbRest = (typed: string, top: Action | undefined) =>
  typed === "" || top === undefined
    ? ""
    : restOf(true, [
        ...templateOf(top.phrase.steps),
        ...(addable(top.phrase.options).length > 0 ? [OPTIONS] : []),
      ]);

/// The other actions whose verb or keyword starts with `typed`, when `typed` goes past a shorter
/// verb. "withdraw sta" is a withdrawal's amount as well as the start of "withdraw stake".
function longerVerbHint(typed: string, { context, action, acting }: SlotContext): Hinted | null {
  if (typed.trim().length <= action.phrase.verb.length) return null;

  const offered = actionsIn(context.offered, acting.scope);
  const others = rankedActions(
    acting.stored === true ? storable(offered) : offered,
    context,
    acting
  ).filter((other) => other.id !== action.id);
  const named = others.filter((other) => startsWith(other.phrase.verb, typed));
  const items = [
    ...named.map((other) => verbRow(other, context, acting.scope)),
    ...keywordRows(
      typed.trim(),
      others.filter((other) => !named.includes(other)),
      context,
      acting.scope
    ),
  ];
  if (items.length === 0) return null;

  return {
    header: { label: "Action", hint: "what to do" },
    items,
    tab: tabOf(items, typed),
    completion: completionOf(items, typed),
    rest: verbRest(typed, named[0]),
    active: { kind: "verb" },
    pending: [],
  };
}

/// The verb: every action whose verb starts with what precedes the caret, then each action that a
/// keyword finds, then each that an implementation's name finds. A verb is written whole, so
/// "create t" becomes "create token". A multisig's page then offers a wallet's commands as proposals.
function verbHint(typed: string, context: CommandContext, acting: Acting): Hinted {
  const stored = acting.stored === true;
  const offered = actionsIn(context.offered, acting.scope);
  const all = rankedActions(stored ? storable(offered) : offered, context, acting);
  const said = typed.trim().toLowerCase();
  const whole = all.find(
    (action) =>
      action.phrase.verb === said && !action.phrase.steps.some((step) => step.kind === "slot")
  );
  const started = all.filter((action) => startsWith(action.phrase.verb, typed));
  const actions = [
    ...started.filter((action) => action.phrase.verb === said),
    ...started.filter((action) => action.phrase.verb !== said),
  ].filter((action) => action !== whole);
  const others = all.filter((action) => !started.includes(action));
  const searched =
    typed.trim() === ""
      ? []
      : [
          ...keywordRows(typed.trim(), others, context, acting.scope),
          ...implementationRows(typed.trim(), all, context),
        ];
  const rows = actions.map((action) => verbRow(action, context, acting.scope));
  const proposed =
    acting.scope === "multisig" && actions.length === 0 ? proposedRows(typed, context) : [];
  const items = [
    ...rows,
    ...proposed,
    ...searched,
    ...keywordCommands(typed, others, context, acting),
  ];
  const problem =
    stored || acting.scope === "multisig" ? typedStoreProblem(typed, context.offered) : null;

  return {
    header: whole === undefined ? verbHeader(typed, items, proposed, problem) : COMPLETE,
    items,
    tab: tabOf(items, typed),
    completion: completionOf(items, typed),
    rest: verbRest(typed, actions[0]),
    active: { kind: "verb" },
    pending: [],
  };
}

function prefixed(hint: Hint, key: string, offset: number): Hint {
  const active =
    hint.active?.kind === "slot"
      ? { kind: "slot" as const, key: `${key}/${hint.active.key}` }
      : hint.active;
  return { ...hint, start: hint.start + offset, end: hint.end + offset, active };
}

/// The nested command's hint, once the caret is past the start of an intent slot.
function nestedHint(
  text: string,
  caret: number,
  words: Word[],
  parsed: Parsed,
  context: CommandContext
): Hint | null {
  const nested = parsed.nested;
  if (nested === null) return null;

  const offset = words[nested.at]?.start ?? caret;
  const hint = hintIn(text.slice(offset), caret - offset, context, nested.parsed.acting);
  return prefixed(hint, nested.key, offset);
}

function hintIn(
  text: string,
  caret: number,
  context: CommandContext,
  acting: Acting,
  chosen: string | null = null
): Hint {
  const words = wordsOf(text);
  const at = caretWord(text, words, caret);
  const parsed = parseIn([...words.slice(0, at.index), at.word], context, acting);
  const inNested = parsed.nested !== null && at.index >= parsed.nested.at;
  const nested = inNested ? nestedHint(text, caret, words, parsed, context) : null;
  if (nested !== null) return nested;

  const before = parseIn(words.slice(0, at.index), context, acting);
  const { action } = before;
  const start = words[0]?.start ?? at.word.start;
  const typed = text.slice(start, caret).replace(/\s+/g, " ");
  if (action === null) return { start, end: at.word.end, ...verbHint(typed, context, acting) };

  const raw = text.slice(at.word.start, at.word.end);
  // The words after the caret count too, so a mint that a command names later sets the amount's.
  const whole = parseIn(
    words.filter((word) => word !== at.word),
    context,
    acting
  );
  const values = { ...whole.values, ...before.values };
  const slot: SlotContext = { context, action, values, acting };
  // A caret at the end of its word holds that word's value, so Tab after a whole list value moves on.
  const ended = at.typed !== "" && caret === at.word.end;
  const held = ended ? parsed.values : before.values;
  const listed = listAddedTo(parsed, at, ended);
  const listedOption = action.phrase.options.find((option) => option.slot === listed);
  const pending = listedOption ?? pendingOption(words.slice(0, at.index), action.phrase.options);
  const hint =
    pending === undefined
      ? slotHint(at, raw, before, slot, chosen ?? listed?.key ?? null, held)
      : optionValueHint(at, raw, pending, slot, held, before);
  const typedWords = [...words.slice(0, at.index), ...(at.typed === "" ? [] : [at.word])];
  const tails = tailRows(typedWords, typed, raw, action, context, acting);
  const items = [...tails, ...hint.items];
  const longer = items.length === 0 ? longerVerbHint(typed, slot) : null;
  if (longer !== null) return { start, end: at.word.end, ...longer };

  return { start: at.word.start, end: at.word.end, ...hint, items: items.slice(0, LIMIT) };
}

/// The hint for the caret at `caret` in `text`. `chosen` names a slot that the caret fills even
/// when an earlier slot is empty, such as one whose chip the person clicked. A caret after `then`
/// reads the step that the keyword starts (`then.ts`).
export function hintAt(
  text: string,
  caret: number,
  context: CommandContext,
  chosen: string | null = null
): Hint {
  const { next } = firstStep(text, context);
  if (next === null || caret <= next.start)
    return hintIn(text.slice(0, next?.start), caret, context, topActing(context), chosen);

  const hint = hintAt(next.text, caret - next.start, context, chosen);
  return { ...hint, start: hint.start + next.start, end: hint.end + next.start, active: null };
}
