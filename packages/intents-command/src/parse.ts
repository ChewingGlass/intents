// Reads a command into an action and its values, and writes values back as a command. The verb is
// an action's whole phrase. Each later word fills the first step from the current one that it names
// exactly, so a skipped filler word does not matter. Any other word fills the next slot, so a wrong
// value still shows, with its problem. An intent slot reads the rest as a nested command.

import { type Action, actionsIn } from "#/model/actions";
import { isAddress } from "#/model/addresses";
import type { OptionStep, SlotStep, Step } from "#/model/grammar";
import { type Choice, choicesFor, type SlotContext } from "./choices";
import { type Acting, type CommandContext, nestedActing, topActing } from "./context";
import { fillersFrom } from "./template";
import { type Word, wordsOf } from "./words";

/// What a word does in the command. A slot word names its slot by its key, and a nested command's
/// slot by `<intent key>/<key>`.
export type Role =
  | { kind: "verb" }
  | { kind: "word" }
  | { kind: "slot"; key: string }
  | { kind: "extra" };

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

/// The action whose whole verb starts the command, the longest one.
export function verbOf(words: Word[], actions: Action[]): VerbMatch | null {
  return actions
    .map((action) => ({ action, parts: lowerWords(action.phrase.verb) }))
    .filter(({ parts }) => parts.every((part, index) => words[index]?.value.toLowerCase() === part))
    .reduce<VerbMatch | null>(
      (best, { action, parts }) =>
        parts.length > (best?.length ?? 0) ? { action, length: parts.length } : best,
      null
    );
}

interface Hit {
  length: number;
  value: string;
}

/// The choice that covers the most words from `at`, the first one on a tie.
function matchChoice(choices: Choice[], words: Word[], at: number): Hit | null {
  return choices
    .map((choice) => ({
      value: choice.key,
      length: Math.max(...[choice.key, ...choice.names].map((name) => coverage(name, words, at))),
    }))
    .reduce<Hit | null>(
      (top, hit) => (hit.length > 0 && hit.length > (top?.length ?? 0) ? hit : top),
      null
    );
}

/// The fewest leading words of the choice `key` that name it and no other choice, lowercase as a
/// person types them. An address keeps its case. Null when no run of its words names it alone.
export function typedKey(key: string, choices: Choice[]): string | null {
  if (isAddress(key)) return key;

  const others = choices.filter((choice) => choice.key !== key);
  const parts = key.toLowerCase().split(/\s+/);
  const runs = parts.map((_, at) => parts.slice(0, at + 1).join(" "));
  return (
    runs.find((run, at) => {
      const words = wordsOf(run);
      const hit = matchChoice(choices, words, 0);
      const other = matchChoice(others, words, 0)?.length ?? 0;
      return hit?.value === key && hit.length === at + 1 && other < hit.length;
    }) ?? null
  );
}

/// The words a step names exactly from `at`, or null. Free text names no step exactly.
export function exactHit(step: Step, words: Word[], at: number, slot: SlotContext): Hit | null {
  const value = words[at]?.value ?? "";
  const plain = { length: 1, value };
  if (step.kind === "word") return step.words.includes(value.toLowerCase()) ? plain : null;

  const choices = () => matchChoice(choicesFor(step, slot), words, at);
  switch (step.type.kind) {
    case "amount":
      return AMOUNT.test(value) ? plain : null;
    case "integer":
      return INTEGER.test(value) ? plain : choices();
    case "string":
    case "intent":
      return null;
    case "address":
      return isAddress(value) ? plain : choices();
    case "mint":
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
/// names exactly, a filler word typed again, and else the next slot as typed.
function place(walk: Walk, words: Word[], at: number, slot: SlotContext): Placed | null {
  const { steps } = slot.action.phrase;
  const here = { ...slot, values: walk.values };
  const hits = (keep: (step: Step, index: number) => boolean) =>
    steps.flatMap((step, index) => {
      const hit = keep(step, index) ? exactHit(step, words, at, here) : null;
      return hit === null ? [] : [{ step, index, hit }];
    });
  const [exact] = [
    ...hits((_, index) => index >= walk.next),
    ...hits((step) => step.kind === "slot" && (walk.values[step.key] ?? "") === ""),
    ...hits((step) => step.kind === "word"),
  ];
  if (exact !== undefined) return exact;

  const index = steps.findIndex((step, from) => from >= walk.next && step.kind === "slot");
  const step = steps[index];
  if (step?.kind !== "slot") return null;

  return { step, index, hit: { length: 1, value: words[at]?.value ?? "" } };
}

function walkOne(walk: Walk, words: Word[], at: number, slot: SlotContext) {
  const placed = place(walk, words, at, slot);
  if (placed === null) {
    const extra: Role = { kind: "extra" };
    return { walk: { ...walk, roles: [...walk.roles, extra] }, length: 1 };
  }

  const { step, index, hit } = placed;
  const role: Role = step.kind === "word" ? { kind: "word" } : { kind: "slot", key: step.key };
  const values = step.kind === "slot" ? { ...walk.values, [step.key]: hit.value } : walk.values;
  const roles = [...walk.roles, ...Array.from({ length: hit.length }, () => role)];
  return { walk: { values, roles, next: Math.max(walk.next, index + 1) }, length: hit.length };
}

/// The option whose words start at `at`.
export function optionAt(options: OptionStep[], words: Word[], at: number): OptionStep | undefined {
  return options.find((option) =>
    option.words.every((part, offset) => words[at + offset]?.value.toLowerCase() === part)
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
  const exact = none ? null : exactHit(option.slot, words, valueAt, here);
  const length = exact?.length ?? 1;
  const valueRoles = Array.from({ length }, (): Role => ({ kind: "slot", key: option.slot.key }));
  const values = { ...walk.values, [option.slot.key]: none ? "" : (exact?.value ?? typed) };

  return {
    walk: { ...walk, values, roles: [...walk.roles, ...phrase, ...valueRoles] },
    length: phrase.length + length,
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

export function parseIn(words: Word[], context: CommandContext, acting: Acting): Parsed {
  const verb = verbOf(words, actionsIn(context.offered, acting.scope));
  if (verb === null) {
    const roles = words.map((): Role => ({ kind: "extra" }));
    return { action: null, values: {}, nested: null, acting, roles, next: 0 };
  }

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

export function parse(words: Word[], context: CommandContext): Parsed {
  return parseIn(words, context, topActing(context));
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
export function commandAt(action: Action): Placement {
  const text = `${[action.phrase.verb, ...fillersFrom(action.phrase.steps, 0)].join(" ")} `;

  return { text, caret: text.length };
}
