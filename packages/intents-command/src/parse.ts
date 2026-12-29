// Reads a command into an action and its values, and writes values back as a command. The verb is
// an action's whole phrase. Each later word fills the first step from the current one that it names
// exactly, so a skipped filler word does not matter. Any other word fills the next slot, so a wrong
// value still shows, with its problem. An intent slot reads the rest as a nested command. In a slot
// that takes a list, each word after a comma adds a value, until a filler word or an option's words.

import { type Action, actionsIn, byRank, organizationOf, spokenVerb } from "#/model/actions";
import { isAddress } from "#/model/addresses";
import { durationIn, durationUnit, unitOfWord } from "#/model/durations";
import type { OptionStep, ScopeKind, SlotStep, Step } from "#/model/grammar";
import type { Offered } from "#/model/offered";
import { namesProposal } from "#/model/proposals";
import {
  type Choice,
  choicesFor,
  earlierAmounts,
  knownMints,
  resolvedValue,
  type SlotContext,
} from "./choices";
import { type Acting, type CommandContext, nestedActing, topActing } from "./context";
import { repeatedValues } from "./parallel-lists";
import { fillersFrom } from "./template";
import { type Word, wordsOf } from "./words";

/// What a word does in the command. A slot word names its slot by its key, and a nested command's
/// slot by `<intent key>/<key>`.
export type Role =
  | { kind: "verb" }
  | { kind: "word" }
  | { kind: "slot"; key: string }
  | { kind: "extra"; word: string }
  | { kind: "unit"; key: string; word: string };

type UnitRole = Extract<Role, { kind: "unit" }>;

export interface Parsed {
  action: Action | null;
  values: Readonly<Record<string, string>>;
  /// The command in the intent slot, the slot's key, and the index of its first word.
  nested: { key: string; parsed: Parsed; at: number } | null;
  acting: Acting;
  /** Each word's role, by word index. */
  roles: Role[];
  /** The step after the last step that a word filled. */
  next: number;
}

const AMOUNT = /^(\d+(\.\d*)?|\.\d+|all)$/i;
const INTEGER = /^\d+$/;

const lowerWords = (name: string) => name.toLowerCase().split(/\s+/);

/// How many words from `at` a name covers: the whole name in one quoted word, or a run of words
/// that starts the name, such as "kamino" for "Kamino Lend USDC".
function coverage(name: string, words: Word[], at: number): number {
  if (words[at]?.value.toLowerCase() === name.toLowerCase()) return 1;

  const parts = lowerWords(name);
  const run = parts.findIndex((part, offset) => words[at + offset]?.value.toLowerCase() !== part);
  return run === -1 ? parts.length : run;
}

export interface VerbMatch {
  action: Action;
  length: number;
}

/// The actions whose whole verb starts the command, each with the longest such verb.
function verbsOf(words: Word[], actions: Action[]): VerbMatch[] {
  const matched = actions
    .map((action) => ({ action, length: lowerWords(action.phrase.verb).length }))
    .filter(({ action }) =>
      lowerWords(action.phrase.verb).every(
        (part, index) => words[index]?.value.toLowerCase() === part
      )
    );
  const longest = Math.max(0, ...matched.map((match) => match.length));

  return matched.filter((match) => match.length === longest);
}

interface Hit {
  length: number;
  value: string;
}

function matchChoice(choices: Choice[], words: Word[], at: number): Hit | null {
  const matches = choices.flatMap((choice) =>
    [choice.key, ...choice.names].map((name) => {
      const exactAddress = isAddress(name);
      const length = exactAddress ? Number(words[at]?.value === name) : coverage(name, words, at);
      const typed = words
        .slice(at, at + length)
        .map((word) => word.value)
        .join(" ");
      const exact = exactAddress ? typed === name : typed.toLowerCase() === name.toLowerCase();
      return { choice, length, exact, typed };
    })
  );
  const length = Math.max(0, ...matches.map((match) => match.length));
  if (length === 0) return null;

  const longest = matches.filter((match) => match.length === length);
  const exact = longest.filter((match) => match.exact);
  const best = exact.length === 0 ? longest : exact;
  const [first] = best;
  if (first === undefined) return null;

  const unique = best.every((match) => match.choice.value === first.choice.value);
  return { length, value: unique ? first.choice.key : first.typed };
}

/// Whether the parse reads `text` back as the choice `key` and no other.
export function readsBack(text: string, key: string, choices: Choice[]): boolean {
  const words = wordsOf(text);
  const hit = matchChoice(choices, words, 0);
  const others = choices.filter((choice) => choice.key !== key);
  const other = matchChoice(others, words, 0)?.length ?? 0;
  return hit?.value === key && hit.length === words.length && other < hit.length;
}

/// The whole name of the choice `key`, lowercase as a person types it. An address, and a key whose
/// case matters, keep their case.
/// Null when the parse does not read the name back as this choice, so the name needs quotes.
export function typedKey(key: string, choices: Choice[]): string | null {
  const exact = choices.some((choice) => choice.key === key && choice.exact === true);
  if (isAddress(key) || exact) return key;

  const typed = key.toLowerCase();
  return readsBack(typed, key, choices) ? typed : null;
}

/// Whether a typed word is the filler `words`: its own word, or a synonym that is no filler word, no
/// option's first word and no action's first verb word of its own. Then "to" stays the filler of a
/// display that writes "to", whatever "for" takes.
function fillerHit(words: readonly string[], value: string, slot: SlotContext): boolean {
  const typed = value.toLowerCase();
  if (words[0] === typed) return true;
  if (!words.includes(typed)) return false;

  const { steps, options } = slot.action.phrase;
  const verbs = actionsIn(slot.context.offered, slot.acting.scope).map(
    (action) => lowerWords(action.phrase.verb)[0]
  );
  const named = [
    ...steps.flatMap((step) => (step.kind === "word" ? [step.words[0]] : [])),
    ...options.map((option) => option.words[0]),
    ...verbs,
  ];
  return !named.includes(typed);
}

/// The number of a proposal that no choice names, typed as "#8".
function proposalNumber(step: SlotStep, typed: string): Hit | null {
  const digits = /^#(\d+)$/.exec(typed)?.[1];
  return digits === undefined || !namesProposal(step.type) ? null : { length: 1, value: digits };
}

/// The words a step names exactly from `at`, or null. Free text names no step exactly.
/// A duration: a number, a number with its unit in one word, such as "90s", or a number and a unit
/// word, such as "3 days".
function durationHit(words: Word[], at: number): Hit | null {
  const value = words[at]?.value ?? "";
  const unit = words[at + 1]?.value ?? "";
  if (INTEGER.test(value) && unitOfWord(unit) !== null)
    return { length: 2, value: `${value} ${unit}` };

  return /^\d+[a-z]*$/i.test(value) && durationIn(value, "seconds") !== null
    ? { length: 1, value }
    : null;
}

export function exactHit(step: Step, words: Word[], at: number, slot: SlotContext): Hit | null {
  const value = words[at]?.value ?? "";
  const plain = { length: 1, value };
  if (step.kind === "word") return fillerHit(step.words, value, slot) ? plain : null;

  const choices = () => matchChoice(choicesFor(step, slot), words, at);
  switch (step.type.kind) {
    case "amount":
      return AMOUNT.test(value) ? plain : matchChoice(earlierAmounts(slot), words, at);
    case "integer":
      return durationUnit(step.type.labelKind) !== null
        ? durationHit(words, at)
        : INTEGER.test(value)
          ? plain
          : (choices() ?? proposalNumber(step, value));
    case "intent":
      return null;
    case "address":
    case "mint":
      return isAddress(value) ? plain : choices();
    case "string":
    case "bool":
    case "implementation":
      return choices();
  }
}

interface Walk {
  values: Record<string, string>;
  roles: Role[];
  next: number;
}

interface Placed {
  step: Step;
  index: number;
  hit: Hit;
}

/// Where the word at `at` goes. In order: a later step it names exactly, an empty earlier slot it
/// names exactly, a filler word typed again, and else the next slot as typed. A word never passes an
/// empty slot of its own kind, so "swap 1 usdc for sol" sells USDC even when no USDC is held.
function place(walk: Walk, words: Word[], at: number, slot: SlotContext): Placed | null {
  const { steps } = slot.action.phrase;
  const here = { ...slot, values: walk.values };
  const empty = (step: Step) => step.kind === "slot" && (walk.values[step.key] ?? "") === "";
  const passesOwnKind = (step: Step, index: number) =>
    step.kind === "slot" &&
    steps
      .slice(walk.next, index)
      .some(
        (earlier) =>
          empty(earlier) && earlier.kind === "slot" && earlier.type.kind === step.type.kind
      );
  const hits = (keep: (step: Step, index: number) => boolean) =>
    steps.flatMap((step, index) => {
      const hit =
        keep(step, index) && !passesOwnKind(step, index) ? exactHit(step, words, at, here) : null;
      return hit === null ? [] : [{ step, index, hit }];
    });
  const [exact] = [
    ...hits((_, index) => index >= walk.next),
    ...hits(empty),
    ...hits((step) => step.kind === "word"),
  ];
  if (exact !== undefined) return exact;

  const index = steps.findIndex((step, from) => from >= walk.next && step.kind === "slot");
  const step = steps[index];
  if (step?.kind !== "slot") return null;

  return { step, index, hit: { length: 1, value: words[at]?.value ?? "" } };
}

/// Whether the word at `at` is a filler word or starts an option, which ends a list.
function endsList(words: Word[], at: number, phrase: Action["phrase"]): boolean {
  const value = words[at]?.value.toLowerCase() ?? "";
  const filler = phrase.steps.some((step) => step.kind === "word" && step.words.includes(value));
  return filler || optionAt(phrase.options, words, at) !== undefined;
}

/// A list slot's hit from its first value. Each later word after a comma adds the value that it
/// names. An empty word, such as the caret's after a comma, adds no value.
function listHit(step: SlotStep, first: Hit, words: Word[], at: number, slot: SlotContext): Hit {
  const valueAt = at + first.length;
  const next = words[valueAt];
  if (next === undefined || !next.commaBefore || endsList(words, valueAt, slot.action.phrase))
    return first;

  const part = exactHit(step, words, valueAt, slot) ?? { length: 1, value: next.value };
  const values = [first.value, part.value].filter((value) => value !== "");
  const joined = { length: first.length + part.length, value: values.join(",") };
  return listHit(step, joined, words, at, slot);
}

/// A text slot that ends the command takes each word up to an option's words, so a memo of several
/// words needs no quotes. A comma between two of its words stays in the text.
function textHit(words: Word[], at: number, phrase: Action["phrase"]): Hit {
  const end = words.findIndex(
    (_, index) => index > at && optionAt(phrase.options, words, index) !== undefined
  );
  const text = words.slice(at, end === -1 ? words.length : end);
  const value = text
    .map((word, index) => `${index === 0 ? "" : word.commaBefore ? ", " : " "}${word.value}`)
    .join("");

  return { length: text.length, value };
}

/// The hit of the step, with every value of a list, and every word of a text that ends the command.
/// Any other text slot takes one word, which quotes can make several.
function stepHit(
  step: SlotStep,
  hit: Hit,
  words: Word[],
  at: number,
  slot: SlotContext,
  endsCommand: boolean
): Hit {
  if (step.type.list) return listHit(step, hit, words, at, slot);
  if (step.type.kind === "string" && endsCommand) return textHit(words, at, slot.action.phrase);

  return hit;
}

/// The template slot that the word before the walk's next word filled.
function slotBefore(walk: Walk, slot: SlotContext): SlotStep | null {
  const last = walk.roles.at(-1);
  const step = slot.action.phrase.steps.find(
    (one) => one.kind === "slot" && last?.kind === "slot" && one.key === last.key
  );
  return step?.kind === "slot" ? step : null;
}

/// The mint that an amount names itself, such as SOL for a stake.
function literalMint({ type }: SlotStep): string | null {
  const unit = type.kind === "amount" ? type.unit : null;
  return unit !== null && "mint" in unit && isAddress(unit.mint) ? unit.mint : null;
}

/// A token's name, or the mint's own address, after an amount whose interface names its mint is the
/// amount's unit, as in "liquid stake 0.00001 sol in jito". `checked` compares it with the mint.
/// The unit that the display writes after a whole number is one too, as in "by 5000 bps".
function unitWord(walk: Walk, words: Word[], at: number, slot: SlotContext): UnitRole | null {
  const step = slotBefore(walk, slot);
  if (step === null) return null;

  const word = words[at]?.value ?? "";
  if (step.unitWord !== undefined && isSameWord(word.toLowerCase(), step.unitWord))
    return { kind: "unit", key: step.key, word };

  const mint = literalMint(step);
  if (mint === null) return null;

  const known = knownMints(slot, "mint");
  const value = resolvedValue(known, word);
  const named = !isAddress(word) && known.some((choice) => choice.value === value);
  if (value !== mint && !named) return null;

  return { kind: "unit", key: step.key, word };
}

function walkOne(walk: Walk, words: Word[], at: number, slot: SlotContext) {
  const unit = unitWord(walk, words, at, slot);
  if (unit !== null) {
    // A display can write the unit too, as in "stake 1 sol with", so its filler word is then done.
    const filler = slot.action.phrase.steps[walk.next];
    const written = filler?.kind === "word" && filler.words.includes(unit.word.toLowerCase());
    const next = written ? walk.next + 1 : walk.next;
    return { walk: { ...walk, next, roles: [...walk.roles, unit] }, length: 1 };
  }

  const placed = place(walk, words, at, slot);
  if (placed === null) {
    const extra: Role = { kind: "extra", word: words[at]?.value ?? "" };
    return { walk: { ...walk, roles: [...walk.roles, extra] }, length: 1 };
  }

  const { step, index } = placed;
  const here = { ...slot, values: walk.values };
  const last = index === slot.action.phrase.steps.length - 1;
  const hit = step.kind === "slot" ? stepHit(step, placed.hit, words, at, here, last) : placed.hit;
  const role: Role = step.kind === "word" ? { kind: "word" } : { kind: "slot", key: step.key };
  const values = step.kind === "slot" ? { ...walk.values, [step.key]: hit.value } : walk.values;
  const roles = [...walk.roles, ...Array.from({ length: hit.length }, () => role)];
  return { walk: { values, roles, next: Math.max(walk.next, index + 1) }, length: hit.length };
}

/// Whether a typed word is `word`, or the same word without or with an "s" at its end.
const isSameWord = (typed: string, word: string) =>
  typed === word || typed === `${word}s` || `${typed}s` === word;

/// The option whose words start at `at`. The longest wins, so "token b" is not "token" then "b".
export function optionAt(options: OptionStep[], words: Word[], at: number): OptionStep | undefined {
  return options
    .filter((option) =>
      option.words.every((part, offset) =>
        isSameWord(words[at + offset]?.value.toLowerCase() ?? "", part)
      )
    )
    .reduce<OptionStep | undefined>(
      (longest, option) =>
        longest === undefined || option.words.length > longest.words.length ? option : longest,
      undefined
    );
}

/// The walk after an option's words and its value. "none" sets an empty value.
function walkOption(walk: Walk, words: Word[], at: number, option: OptionStep, slot: SlotContext) {
  const phrase = Array.from(option.words, (): Role => ({ kind: "word" }));
  const valueAt = at + option.words.length;
  const typed = words[valueAt]?.value;
  if (typed === undefined)
    return { walk: { ...walk, roles: [...walk.roles, ...phrase] }, length: phrase.length };

  const none = typed.toLowerCase() === "none";
  const here = { ...slot, values: walk.values };
  const typedHit = exactHit(option.slot, words, valueAt, here) ?? { length: 1, value: typed };
  const templateDone = walk.next >= slot.action.phrase.steps.length;
  const hit = none
    ? { length: 1, value: "" }
    : stepHit(option.slot, typedHit, words, valueAt, here, templateDone);
  const valueRole: Role = { kind: "slot", key: option.slot.key };
  const valueRoles = Array.from({ length: hit.length }, () => valueRole);
  const values = { ...walk.values, [option.slot.key]: hit.value };

  return {
    walk: { ...walk, values, roles: [...walk.roles, ...phrase, ...valueRoles] },
    length: phrase.length + hit.length,
  };
}

/// The intent slot, when it is the step that the walk fills next.
function intentNext(walk: Walk, steps: Step[]): SlotStep | null {
  const step = steps.find((candidate, index) => index >= walk.next && candidate.kind === "slot");
  return step?.kind === "slot" && step.type.kind === "intent" ? step : null;
}

function nestedRoles(roles: Role[], key: string): Role[] {
  return roles.map((role) =>
    role.kind === "slot" ? { kind: "slot", key: `${key}/${role.key}` } : role
  );
}

const extraCount = (parsed: Parsed) => parsed.roles.filter((role) => role.kind === "extra").length;

/// The words after the phrase's last slot that the command leaves out, such as "to labeled
/// addresses" of "only allow sends".
export function untypedTail(parsed: Parsed): string[] {
  const steps = parsed.action?.phrase.steps ?? [];
  const lastSlot = steps.map((step) => step.kind === "slot").lastIndexOf(true);
  return fillersFrom(steps, Math.max(parsed.next, lastSlot + 1));
}

/// Whether `reading` reads the command better than `best`: fewer words left over, then fewer words
/// of its phrase's tail left out.
const readsBetter = (reading: Parsed, best: Parsed) =>
  extraCount(reading) !== extraCount(best)
    ? extraCount(reading) < extraCount(best)
    : untypedTail(reading).length < untypedTail(best).length;

/// The organization that the first word names, as in "team.test send 1 sol to bob", or null.
function qualifierOf(words: Word[], context: CommandContext): string | null {
  const first = words[0]?.value.toLowerCase() ?? "";
  const known = context.offered.chosen ?? context.offered.organizations;
  return known.find((organization) => organization.toLowerCase() === first) ?? null;
}

/// Two actions can share a verb, such as a book label and a registry label, or two organizations'
/// sends. The command reads as the one whose words fill the most slots, then the one whose tail it
/// leaves out least. Of those that fill it equally, the higher-ranked organization's reads it. An organization's name before the verb picks
/// that organization's action.
export function parseIn(words: Word[], context: CommandContext, acting: Acting): Parsed {
  const qualifier = qualifierOf(words, context);
  if (qualifier !== null) {
    const inner = readingOf(words.slice(1), context, acting, qualifier);
    const nested = inner.nested === null ? null : { ...inner.nested, at: inner.nested.at + 1 };
    const verb: Role = { kind: "verb" };
    return { ...inner, nested, roles: [verb, ...inner.roles] };
  }

  return readingOf(words, context, acting, null);
}

function readingOf(
  words: Word[],
  context: CommandContext,
  acting: Acting,
  organization: string | null
): Parsed {
  const scoped = actionsIn(context.offered, acting.scope).filter(
    (action) => organization === null || organizationOf(action.id) === organization
  );
  const verbs = verbsOf(words, byRank(scoped, context.offered));
  const readings = verbs.map((verb) => parseAs(verb, words, context, acting));
  const [first] = readings;
  if (first === undefined) {
    const roles = words.map((word): Role => ({ kind: "extra", word: word.value }));
    return { action: null, values: {}, nested: null, acting, roles, next: 0 };
  }

  return readings.reduce((best, reading) => (readsBetter(reading, best) ? reading : best));
}

/// The command read as `action`, even where another action reads it better, or null when the
/// command does not start with the action's verb.
export function parseAsAction(
  action: Action,
  words: Word[],
  context: CommandContext,
  acting: Acting
): Parsed | null {
  const [verb] = verbsOf(words, [action]);
  return verb === undefined ? null : parseAs(verb, words, context, acting);
}

function parseAs(verb: VerbMatch, words: Word[], context: CommandContext, acting: Acting): Parsed {
  const { action } = verb;
  const slot: SlotContext = { context, action, values: {}, acting };
  const verbRoles = Array.from({ length: verb.length }, (): Role => ({ kind: "verb" }));
  let walk: Walk = { values: {}, roles: verbRoles, next: 0 };
  let at = verb.length;

  while (at < words.length) {
    const intent = intentNext(walk, action.phrase.steps);
    const option = optionAt(action.phrase.options, words, at);
    if (intent !== null && option === undefined) {
      const innerActing = nestedActing(context, acting, action, walk.values);
      const inner = parseIn(words.slice(at), context, innerActing);
      const roles = [...walk.roles, ...nestedRoles(inner.roles, intent.key)];
      const next = action.phrase.steps.indexOf(intent) + 1;
      const nested = { key: intent.key, parsed: inner, at };
      return { action, values: walk.values, nested, acting, roles, next };
    }

    const step =
      option === undefined
        ? walkOne(walk, words, at, slot)
        : walkOption(walk, words, at, option, slot);
    walk = step.walk;
    at += step.length;
  }

  return { action, ...walk, nested: null, acting };
}

/// The command with each repeated option that it leaves out (`parallel-lists.ts`).
function withRepeatedValues(parsed: Parsed): Parsed {
  const repeated = parsed.action === null ? {} : repeatedValues(parsed.action, parsed.values);
  const nested =
    parsed.nested === null
      ? null
      : { ...parsed.nested, parsed: withRepeatedValues(parsed.nested.parsed) };

  return { ...parsed, values: { ...repeated, ...parsed.values }, nested };
}

export function parse(words: Word[], context: CommandContext): Parsed {
  return withRepeatedValues(parseIn(words, context, topActing(context)));
}

/// A command written from values, and where its caret goes: the first empty slot, or the end.
export interface Placement {
  text: string;
  caret: number;
  /// The slot that the caret fills, when an earlier slot is empty, such as one whose chip was clicked.
  slot?: string;
}

/// The command that starts `action`, with the caret after its verb and the filler words before its
/// first slot.
export function commandAt(
  action: Action,
  offered?: Offered,
  scope: ScopeKind = "wallet"
): Placement {
  const verb = offered === undefined ? action.phrase.verb : spokenVerb(action, offered, scope);
  const text = `${[verb, ...fillersFrom(action.phrase.steps, 0)].join(" ")} `;

  return { text, caret: text.length };
}
