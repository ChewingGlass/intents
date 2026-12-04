// Reads a command into an action and its slots, and writes slots back as a command. The verb is an
// action's whole phrase. Each later word fills the first step from the current one that it names
// exactly, so "stake 1 jito" skips "sol with". Any other word fills the next slot, so a wrong
// token still shows, with its problem.

import { isAddress } from "@/addresses";
import { type Action, EMPTY_SLOTS, type Slots, type WalletState } from "@/data";
import { type Choice, type Context, choicesFor } from "./choices";
import { targetKey } from "./derive";
import {
  actionsIn,
  isSet,
  type Modifier,
  optionsOf,
  type Scope,
  type SlotStep,
  type Step,
  stepsOf,
  valueAt,
  verbsOf,
  withValue,
} from "./grammar";
import { quoted, type Word } from "./words";

/// What a word does in the command. A slot word names its slot by `targetKey`.
export type Role =
  | { kind: "verb" }
  | { kind: "word" }
  | { kind: "slot"; key: string }
  | { kind: "extra" };

export interface Parsed {
  action: Action | null;
  slots: Slots;
  /** Each word's role, by word index. */
  roles: Role[];
  /** The step after the last step that a word filled. */
  next: number;
}

const AMOUNT = /^(\d+(\.\d*)?|\.\d+)$/;
const INTEGER = /^\d+$/;

const lowerWords = (name: string) => name.toLowerCase().split(/\s+/);

/// How many words from `at` a name covers: the whole name in one quoted word, or a run of words
/// that starts the name, such as "kamino" for Kamino Lend.
function coverage(name: string, words: Word[], at: number): number {
  const first = words[at]?.value.toLowerCase() ?? "";
  if (first === name.toLowerCase()) return 1;

  const parts = lowerWords(name);
  const run = parts.findIndex((part, offset) => words[at + offset]?.value.toLowerCase() !== part);
  return run === -1 ? parts.length : run;
}

/// The action whose whole phrase starts the command, and how many words it takes. A part of a
/// phrase, such as "create", names no action.
export interface VerbMatch {
  action: Action;
  length: number;
}

export function verbOf(words: Word[], wallet: WalletState, scope: Scope): VerbMatch | null {
  const whole = actionsIn(wallet, scope).flatMap((action) =>
    verbsOf(action, wallet, scope)
      .map(lowerWords)
      .filter((parts) => parts.every((part, index) => words[index]?.value.toLowerCase() === part))
      .map((parts) => ({ action, length: parts.length }))
  );
  return whole.reduce<VerbMatch | null>(
    (best, match) => (match.length > (best?.length ?? 0) ? match : best),
    null
  );
}

interface Hit {
  length: number;
  choice: Choice | null;
  value: string;
}

/// The choice that covers the most words from `at`, the first one on a tie.
function matchChoice(choices: Choice[], words: Word[], at: number): Hit | null {
  return choices
    .map((choice) => ({
      choice,
      value: choice.value,
      length: Math.max(...[choice.key, ...choice.names].map((name) => coverage(name, words, at))),
    }))
    .reduce<Hit | null>(
      (top, hit) => (hit.length > 0 && hit.length > (top?.length ?? 0) ? hit : top),
      null
    );
}

/// The words a step names exactly from `at`, or null. Free text names no step exactly.
function exactHit(step: Step, words: Word[], at: number, context: Context): Hit | null {
  const value = words[at]?.value ?? "";
  const plain = { length: 1, choice: null, value };
  if (step.kind === "word") return step.words.includes(value.toLowerCase()) ? plain : null;

  switch (step.holds) {
    case "amount":
      return AMOUNT.test(value) ? plain : null;
    case "integer":
      return INTEGER.test(value) ? plain : null;
    case "name":
    case "symbol":
    case "text":
    case "list":
      return null;
    case "recipient":
      return isAddress(value) ? plain : matchChoice(choicesFor(step, context, "match"), words, at);
    case "token":
    case "stakeWith":
    case "position":
    case "proposal":
    case "provider":
    case "flag":
      return matchChoice(choicesFor(step, context, "match"), words, at);
  }
}

interface Walk {
  slots: Slots;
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
function place(
  walk: Walk,
  words: Word[],
  at: number,
  steps: Step[],
  context: Context
): Placed | null {
  const here = { ...context, slots: walk.slots };
  const hits = (keep: (step: Step, index: number) => boolean) =>
    steps.flatMap((step, index) => {
      const hit = keep(step, index) ? exactHit(step, words, at, here) : null;
      return hit === null ? [] : [{ step, index, hit }];
    });
  const [exact] = [
    ...hits((_, index) => index >= walk.next),
    ...hits((step) => step.kind === "slot" && valueAt(walk.slots, step.target) === ""),
    ...hits((step) => step.kind === "word"),
  ];
  if (exact !== undefined) return exact;

  const index = steps.findIndex((step, from) => from >= walk.next && step.kind === "slot");
  const step = steps[index];
  if (step?.kind !== "slot") return null;

  const raw = words[at]?.value ?? "";
  const value = step.holds === "symbol" ? raw.toUpperCase() : raw;
  return { step, index, hit: { length: 1, choice: null, value } };
}

/// The value a hit writes. A generic action's input takes the choice's address.
function writtenValue(step: SlotStep, hit: Hit): string {
  return "input" in step.target ? (hit.choice?.address ?? hit.value) : hit.value;
}

/// The walk after the word or phrase at `at`, and how many words it took.
function walkOne(walk: Walk, words: Word[], at: number, steps: Step[], context: Context) {
  const placed = place(walk, words, at, steps, context);
  if (placed === null) {
    const extra: Role = { kind: "extra" };
    return { walk: { ...walk, roles: [...walk.roles, extra] }, length: 1 };
  }

  const { step, index, hit } = placed;
  const role: Role =
    step.kind === "word" ? { kind: "word" } : { kind: "slot", key: targetKey(step.target) };
  const slots =
    step.kind === "slot" ? withValue(walk.slots, step.target, writtenValue(step, hit)) : walk.slots;
  const roles = [...walk.roles, ...Array.from({ length: hit.length }, () => role)];
  return { walk: { slots, roles, next: Math.max(walk.next, index + 1) }, length: hit.length };
}

/// The modifier whose words start at `at`.
export function modifierAt(options: Modifier[], words: Word[], at: number): Modifier | undefined {
  return options.find((option) =>
    option.words.every((part, offset) => words[at + offset]?.value.toLowerCase() === part)
  );
}

/// The walk after a modifier's words and its value. "none" clears an optional address, and a
/// contact's name writes its address. A modifier with no value yet sets nothing.
function walkModifier(walk: Walk, words: Word[], at: number, option: Modifier, context: Context) {
  const phrase = Array.from(option.words, (): Role => ({ kind: "word" }));
  const valueIndex = at + option.words.length;
  const typed = words[valueIndex]?.value;
  if (typed === undefined)
    return { walk: { ...walk, roles: [...walk.roles, ...phrase] }, length: phrase.length };

  const here = { ...context, slots: walk.slots };
  const exact =
    typed.toLowerCase() === "none" ? null : exactHit(option.slot, words, valueIndex, here);
  const value =
    typed.toLowerCase() === "none" ? "" : exact === null ? typed : writtenValue(option.slot, exact);
  const role: Role = { kind: "slot", key: targetKey(option.slot.target) };
  return {
    walk: {
      ...walk,
      slots: withValue(walk.slots, option.slot.target, value),
      roles: [...walk.roles, ...phrase, role],
    },
    length: phrase.length + 1,
  };
}

export function baseSlots(scope: Scope): Slots {
  return { ...EMPTY_SLOTS, multisig: scope.kind === "multisig" ? scope.name : "" };
}

export function parse(words: Word[], wallet: WalletState, scope: Scope): Parsed {
  const slots = baseSlots(scope);
  const verb = verbOf(words, wallet, scope);
  if (verb === null) {
    return { action: null, slots, roles: words.map(() => ({ kind: "extra" })), next: 0 };
  }

  const { action } = verb;
  const steps = stepsOf(action, wallet);
  const options = optionsOf(action, wallet);
  const context: Context = { action, slots, wallet, scope };
  let walk: Walk = {
    slots,
    roles: Array.from({ length: verb.length }, (): Role => ({ kind: "verb" })),
    next: 0,
  };
  let at = verb.length;
  while (at < words.length) {
    const option = modifierAt(options, words, at);
    const step =
      option === undefined
        ? walkOne(walk, words, at, steps, context)
        : walkModifier(walk, words, at, option, context);
    walk = step.walk;
    at += step.length;
  }

  return { action, ...walk };
}

/// A command written from slots, and where its caret goes: the first empty slot, or the end.
export interface Placement {
  text: string;
  caret: number;
}

/// The command that names `slots` for `action`, so a pick or a form edit shows in the box. Filler
/// words show up to the last filled slot. An empty slot before a filled one leaves a gap for the
/// caret, as in "swap  SOL GLAS".
export function commandAt(
  action: Action,
  slots: Slots,
  wallet: WalletState,
  scope: Scope
): Placement {
  const context: Context = { action, slots, wallet, scope };
  const steps = stepsOf(action, wallet);
  const filled = steps.map((step) => step.kind === "slot" && valueAt(slots, step.target) !== "");
  const keyOf = (step: SlotStep, value: string) =>
    choicesFor(step, context, "match").find(
      (choice) => choice.value === value || choice.address === value
    )?.key ?? value;
  const parts = steps.slice(0, filled.lastIndexOf(true) + 1).map((step) => {
    if (step.kind === "word") return step.words[0] ?? "";

    const value = valueAt(slots, step.target);
    return value === "" ? null : quoted(keyOf(step, value));
  });
  const modifiers = optionsOf(action, wallet)
    .filter((option) => isSet(slots, option.slot.target))
    .flatMap((option) => {
      const value = valueAt(slots, option.slot.target);
      return [...option.words, value === "" ? "none" : quoted(keyOf(option.slot, value))];
    });
  const verb = verbsOf(action, wallet, scope)[0] ?? "";
  const text = `${[verb, ...parts.map((part) => part ?? ""), ...modifiers].join(" ")} `;
  const gap = parts.indexOf(null);
  const caret =
    gap === -1
      ? text.length
      : [verb, ...parts.slice(0, gap).map((part) => part ?? "")].join(" ").length + 1;

  return { text, caret };
}

export function commandText(
  action: Action,
  slots: Slots,
  wallet: WalletState,
  scope: Scope
): string {
  return commandAt(action, slots, wallet, scope).text;
}
