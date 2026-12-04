// What the box offers for the word under the caret: a header that names the slot, the suggestions
// for it, the ghost text after the caret, and what Tab writes. Filler words are never offered: an
// accepted value carries the filler words after it, and the ghost shows them in the template.

import { amountUnit, spentFrom, type WalletState } from "@/data";
import { balance, formatAmount } from "@/tokens";
import { type Choice, type Context, choicesFor } from "./choices";
import { targetKey } from "./derive";
import {
  actionsIn,
  fillersFrom,
  isSet,
  type Modifier,
  optionsOf,
  placeholder,
  type Scope,
  type SlotStep,
  type Step,
  stepsOf,
  verbsOf,
} from "./grammar";
import { modifierAt, type Parsed, parse, type Role } from "./parse";
import { type CaretWord, caretWord, quoted, type Word, wordsOf } from "./words";

export interface Suggestion {
  id: string;
  /** The text that replaces the caret word: the value, the filler words after it, and a space. */
  insert: string;
  /** The value alone, whose rest the ghost shows after the caret. */
  word: string;
  label: string;
  detail: string;
}

/// The slot the caret fills, as the list's header names it: "Token", "a token".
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
  /** The template after it, such as ` to <recipient>`. */
  rest: string;
  /** The caret word's role, which the slot chips mark. */
  active: Role | null;
}

type Hinted = Omit<Hint, "start" | "end">;

const LIMIT = 40;

const COMPLETE: Hinted = {
  header: { label: "Complete", hint: "nothing more to type" },
  items: [],
  tab: null,
  completion: "",
  rest: "",
  active: null,
};

const startsWith = (text: string, typed: string) =>
  text.toLowerCase().startsWith(typed.toLowerCase());

/// Whether a name, or any word of it, starts with what the caret word holds.
const offers = (typed: string, ...names: string[]) =>
  names.some(
    (name) => startsWith(name, typed) || name.split(/\s+/).some((part) => startsWith(part, typed))
  );

/// The steps as a template: filler words as they are, and slots as placeholders.
const templateOf = (steps: Step[]) =>
  steps.map((step) => (step.kind === "word" ? (step.words[0] ?? "") : placeholder(step.label)));

const joined = (...parts: string[]) => `${parts.filter((part) => part !== "").join(" ")} `;

/// The rest of the typed text, when the first suggestion's value starts with it.
function completionOf(items: Suggestion[], typed: string): string {
  const top = items[0]?.word ?? "";
  return typed !== "" && top.length > typed.length && startsWith(top, typed)
    ? top.slice(typed.length)
    : "";
}

/// Joins the template after the caret. It starts with a space after typed text or a completion.
function restOf(spaced: boolean, parts: string[]): string {
  const text = parts.join(" ");
  return text === "" ? "" : spaced ? ` ${text}` : text;
}

/// The amount's header names what the vault holds once the slots say which token it spends.
function headerOf(step: SlotStep, context: Context): Header {
  const { action, slots, wallet } = context;
  const unit = amountUnit(action, slots);
  const counts =
    step.holds === "amount" && unit !== "" && !["createToken", "mintToken"].includes(action.id);
  if (!counts) return { label: step.label, hint: step.hint };

  const source = spentFrom(action, wallet, slots);
  const held = `${formatAmount(balance(source.holdings, unit))} ${unit}`;
  return { label: step.label, hint: `${step.hint}. ${source.owner} holds ${held}` };
}

/// The slot the caret fills: the next one, or else the first earlier one left empty, with the
/// filler words before it that the command does not hold yet and the ones after it.
function slotAt(steps: Step[], parsed: Parsed) {
  const later = steps.findIndex((step, index) => index >= parsed.next && step.kind === "slot");
  const index =
    later !== -1
      ? later
      : steps.findIndex(
          (step) =>
            step.kind === "slot" &&
            ("page" in step.target
              ? parsed.slots[step.target.page] === ""
              : !(step.target.input in parsed.slots.values))
        );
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

/// What the ghost shows: the template from the slot when the caret word is empty, the rest of a
/// filler word being typed, or else the rest of the first suggestion.
function ghostOf(caret: CaretWord, at: SlotHere, items: Suggestion[], after: string[]) {
  const [first = "", ...lead] = at.lead;
  const slot = placeholder(at.step.label);
  if (caret.typed === "") return { completion: "", parts: [...at.lead, slot, ...after] };
  if (first !== "" && startsWith(first, caret.typed)) {
    return { completion: first.slice(caret.typed.length), parts: [...lead, slot, ...after] };
  }

  return { completion: completionOf(items, caret.typed), parts: after };
}

/// The choices that the typed text starts. When none that the action can use match, the others of
/// the slot's type do, so "us" still reads as USDC and its problem shows.
function slotItems(at: SlotHere, typed: string, context: Context): Suggestion[] {
  const lowercase = typed !== "" && typed === typed.toLowerCase();
  const matching = (purpose: "suggest" | "match") =>
    choicesFor(at.step, context, purpose).filter((choice) =>
      offers(typed, choice.key, choice.label, ...choice.names)
    );
  const usable = matching("suggest");
  const choices = usable.length > 0 || typed === "" ? usable : matching("match");

  return choices.map((choice) => {
    const word = lowercase && choice.exact !== true ? choice.key.toLowerCase() : choice.key;
    return {
      id: `${targetKey(at.step.target)}-${choice.key}`,
      insert: joined(...at.lead, quoted(word), ...at.trail),
      word,
      label: choice.label,
      detail: choice.detail,
    };
  });
}

/// Tab finishes the caret word: the first suggestion, or the word as typed, then the filler
/// words after it. With nothing typed, Tab writes nothing.
function tabOf(caret: CaretWord, raw: string, at: SlotHere, items: Suggestion[]): string | null {
  if (caret.typed === "") return null;

  return items[0]?.insert ?? joined(...at.lead, closed(raw, caret), ...at.trail);
}

/// The caret word as Tab leaves it: a quote that is still open is closed.
const closed = (raw: string, caret: CaretWord) =>
  raw.includes('"') ? quoted(caret.word.value) : raw;

function slotHint(caret: CaretWord, raw: string, parsed: Parsed, context: Context): Hinted {
  const steps = stepsOf(context.action, context.wallet);
  const at = slotAt(steps, parsed);
  const unset = optionsOf(context.action, context.wallet).filter(
    (option) => !isSet(parsed.slots, option.slot.target)
  );
  const options = unset.length > 0 ? [OPTIONS] : [];
  if (at === null) return optionsHint(caret, raw, unset, fillersFrom(steps, parsed.next));

  const typingLead =
    at.lead[0] !== undefined && caret.typed !== "" && startsWith(at.lead[0], caret.typed);
  const items = slotItems(at, typingLead ? "" : caret.typed, context);
  const ghost = ghostOf(caret, at, items, [...templateOf(steps.slice(at.index + 1)), ...options]);

  return {
    header: headerOf(at.step, context),
    items,
    tab: typingLead ? joined(...at.lead) : tabOf(caret, raw, at, items),
    completion: ghost.completion,
    rest: restOf(caret.typed !== "", ghost.parts),
    active: { kind: "slot", key: targetKey(at.step.target) },
  };
}

const OPTIONS = "[options]";

/// Once the template is whole: the modifiers not set yet, each with what the page sends without
/// it. Typed text that names none of them finishes with its filler words.
function optionsHint(caret: CaretWord, raw: string, unset: Modifier[], fillers: string[]): Hinted {
  const items = unset
    .map((option) => ({ option, phrase: option.words.join(" ") }))
    .filter(({ phrase }) => startsWith(phrase, caret.typed))
    .map(({ option, phrase }) => ({
      id: `option-${targetKey(option.slot.target)}`,
      insert: `${phrase} `,
      word: phrase,
      label: phrase,
      detail: option.fallback,
    }));
  const typed = caret.typed !== "";
  const header =
    unset.length === 0
      ? COMPLETE.header
      : { label: "Options", hint: "each shows what the page sends without it" };
  const rest = [...fillers, ...(unset.length > 0 && !typed ? [OPTIONS] : [])];

  return {
    header,
    items,
    tab: typed ? (items[0]?.insert ?? joined(closed(raw, caret), ...fillers)) : null,
    completion: completionOf(items, caret.typed),
    rest: restOf(typed, rest),
    active: null,
  };
}

/// The value of a modifier whose words precede the caret: its slot's choices, and "none" for an
/// input that may be left empty.
function modifierHint(caret: CaretWord, raw: string, option: Modifier, context: Context): Hinted {
  const none: Choice[] =
    option.fallback === "none" && option.slot.holds === "recipient"
      ? [{ value: "", key: "none", names: [], label: "none", detail: "leave it empty" }]
      : [];
  const items = [...none, ...choicesFor(option.slot, context, "suggest")]
    .filter((choice) => offers(caret.typed, choice.key, choice.label, ...choice.names))
    .map((choice) => ({
      id: `${targetKey(option.slot.target)}-${choice.key}`,
      insert: `${quoted(choice.key)} `,
      word: choice.key,
      label: choice.label,
      detail: choice.detail,
    }));
  const typed = caret.typed !== "";

  return {
    header: { label: option.slot.label, hint: option.slot.hint },
    items,
    tab: typed ? (items[0]?.insert ?? `${closed(raw, caret)} `) : null,
    completion: completionOf(items, caret.typed),
    rest: typed ? "" : placeholder(option.slot.label),
    active: { kind: "slot", key: targetKey(option.slot.target) },
  };
}

/// The modifier whose words end just before the caret, with no value yet.
function pendingModifier(before: Word[], options: Modifier[]): Modifier | undefined {
  return options.find(
    (option) => modifierAt([option], before, before.length - option.words.length) !== undefined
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

/// The verb: every action whose phrase starts with what precedes the caret, and each action whose
/// title holds the word. A phrase is written whole, so "create t" becomes "create token".
function verbHint(typed: string, wallet: WalletState, scope: Scope): Hinted {
  const items = actionsIn(wallet, scope).flatMap((action) => {
    const verbs = verbsOf(action, wallet, scope);
    const verb =
      verbs.find((candidate) => startsWith(candidate, typed)) ??
      (typed.length >= 2 && !typed.includes(" ") && offers(typed, action.title)
        ? verbs[0]
        : undefined);
    if (verb === undefined) return [];

    const insert = joined(verb, ...fillersFrom(stepsOf(action, wallet), 0));
    return [
      { id: `verb-${action.interface}`, insert, word: verb, label: verb, detail: action.title },
    ];
  });
  const prefixed = items.filter((item) => startsWith(item.word, typed)).map((item) => item.word);
  const shared = sharedStart(prefixed);
  const tab =
    items.length === 1 ? (items[0]?.insert ?? null) : shared.length > typed.length ? shared : null;
  const top = actionsIn(wallet, scope).find(
    (action) => verbsOf(action, wallet, scope)[0] === items[0]?.word
  );

  const hint = items.length === 0 ? `no action here starts with "${typed}"` : "what to do";
  return {
    header: { label: "Action", hint },
    items,
    tab,
    completion: completionOf(items, typed),
    rest:
      typed === "" || top === undefined
        ? ""
        : restOf(true, [
            ...templateOf(stepsOf(top, wallet)),
            ...(optionsOf(top, wallet).length > 0 ? [OPTIONS] : []),
          ]),
    active: { kind: "verb" },
  };
}

/// The hint for the caret at `caret` in `text`.
export function hintAt(text: string, caret: number, wallet: WalletState, scope: Scope): Hint {
  const words = wordsOf(text);
  const at = caretWord(text, words, caret);
  const before = words.slice(0, at.index);
  const parsed = parse(before, wallet, scope);
  const { action } = parsed;
  if (action === null) {
    const start = words[0]?.start ?? at.word.start;
    const typed = text.slice(start, caret).replace(/\s+/g, " ");
    return { start, end: at.word.end, ...verbHint(typed, wallet, scope) };
  }

  const raw = text.slice(at.word.start, at.word.end);
  const context: Context = { action, slots: parsed.slots, wallet, scope };
  const pending = pendingModifier(before, optionsOf(action, wallet));
  const hint =
    pending === undefined
      ? slotHint(at, raw, parsed, context)
      : modifierHint(at, raw, pending, context);
  return { start: at.word.start, end: at.word.end, ...hint, items: hint.items.slice(0, LIMIT) };
}
