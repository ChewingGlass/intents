// The rules that a typing walk holds the box to. A problem is premature when it is about a slot
// that the person has not reached. It is not actionable when it names the wallet's internals, or
// gives advice that leads nowhere. A dead end is a rest where no row and no slot leads forward.

import { unboundLookupInputs } from "#/lookups";
import type { Action } from "#/model/actions";
import { isAddress } from "#/model/addresses";
import type { SlotStep } from "#/model/grammar";
import type { SlotKind } from "#/model/slot-type";
import { spendsAmount } from "#/outflows";
import type { Parsed } from "#/parse";
import type { Hint } from "#/suggest";

export type FailureKind =
  | "deadEnd"
  | "notOffered"
  | "premature"
  | "notActionable"
  | "notPlanned"
  | "wrongCommand"
  | "wrongValues"
  | "lostUnit"
  | "misleadingHint"
  | "ignoredWords"
  | "offTrack"
  | "silentEmpty"
  | "wrongKind"
  | "hiddenBound"
  | "silentMissing"
  | "longAddress"
  | "missingLine"
  | "rawText"
  | "crashed";

export interface Failure {
  kind: FailureKind;
  /// The index of the step in the walk's transcript.
  step: number;
  detail: string;
}

const INTERNAL: { pattern: RegExp; why: string }[] = [
  { pattern: /cannot be verified before planning/, why: "names an internal check" },
  { pattern: /\.\.(\s|$)/, why: "runs two sentences together" },
  { pattern: /read failed|read did not run|read gave no/, why: "reports a read's internals" },
  { pattern: /No implementation applies\./, why: "lists each implementation's refusal" },
  { pattern: /binds the \w+ read to another/, why: "names an internal read binding" },
  { pattern: /registry offers no|implementations? of the \w+ read appl/, why: "names a read" },
  {
    pattern: /has no unit|need verified units|decimals are unavailable/,
    why: "names a unit check",
  },
  { pattern: /applies check \d+ does not hold/, why: "names an implementation's check by index" },
  { pattern: /all needs a held token/, why: "does not name the token" },
];

/// A label that is an input's key, such as `minOut` or `read:quote`, and no words of the command.
const INTERNAL_LABEL = /^(?:@?[a-z]+[A-Z]\w*|read:\w+|@\w+)$/;

/// Why a problem line does not tell the person what to do, or null when it does.
export function notActionable(label: string, message: string): string | null {
  if (INTERNAL_LABEL.test(label)) return `labels the slot by its key ${label}`;

  return INTERNAL.find((rule) => rule.pattern.test(message))?.why ?? null;
}

function slotsOf(action: Action): SlotStep[] {
  return [
    ...action.phrase.steps.flatMap((step) => (step.kind === "slot" ? [step] : [])),
    ...action.phrase.options.map((option) => option.slot),
  ];
}

/// Whether the person reached the slot `key`: it holds a value, or the caret is at it or past it in
/// the template. The options take any order, so each one counts as reached once the template is
/// whole. A key of a nested command or of a read counts as reached.
export function reached(key: string, parsed: Parsed, active: Hint["active"]): boolean {
  const { action } = parsed;
  if (action === null || (parsed.values[key] ?? "") !== "") return true;

  const template = action.phrase.steps.flatMap((step) => (step.kind === "slot" ? [step.key] : []));
  const caret = active?.kind === "slot" ? template.indexOf(active.key) : -1;
  if (caret === -1) return true;

  const at = template.indexOf(key);
  return at !== -1 && at <= caret;
}

/// The kinds of slot whose values the person can only pick, so an empty list is a dead end.
const PICKED: ReadonlySet<SlotKind> = new Set(["mint", "implementation", "bool"]);

/// Why the person cannot go on from a rest at the end of an incomplete command, or null.
export function deadEnd(hint: Hint, parsed: Parsed): string | null {
  if (hint.header === null) return "the list names no slot and offers nothing";

  const key = hint.active?.kind === "slot" ? hint.active.key : null;
  const slots = parsed.action === null ? [] : slotsOf(parsed.action);
  const kind = slots.find((slot) => slot.key === key)?.type.kind;
  if (kind !== undefined && PICKED.has(kind) && hint.items.length === 0)
    return `the ${hint.header.label} slot takes a pick, and the list offers none`;

  const bound = parsed.action?.phrase.options.find((option) => option.slot.key === key)?.required;
  if (bound === true && hint.items.length === 0)
    return `the ${hint.header.label} bound has no quote to start from`;

  return null;
}

/// Why the slot at the caret hides the unit of an amount input, or null. A bound whose mint is an
/// output takes base units, and its header must say so.
export function lostUnit(hint: Hint, parsed: Parsed): string | null {
  const key = hint.active?.kind === "slot" ? hint.active.key : null;
  const input = parsed.action?.definition.inputs.find((entry) => entry.name === key);
  const slot =
    parsed.action === null ? undefined : slotsOf(parsed.action).find((one) => one.key === key);
  if (input?.display?.amount === undefined || slot?.type.kind === "amount") return null;

  return hint.header?.hint.includes("base units") === true
    ? null
    : `the ${hint.header?.label ?? key} slot takes base units and does not say so`;
}

/// Why the header offers `all`, or names a holding, for an amount that the action does not send, or
/// null. A nested command's slot counts with its own action, which the walk does not check.
export function refusedAll(hint: Hint, parsed: Parsed): string | null {
  const key = hint.active?.kind === "slot" ? hint.active.key : null;
  const own = key !== null && !key.includes("/");
  const claims = / or all|held$/.test(hint.header?.hint ?? "");
  if (parsed.action === null || !own || !claims || hint.header === null) return null;

  return spendsAmount(parsed.action, key)
    ? null
    : `the ${hint.header.label} header says "${hint.header.hint}", and the action does not send it`;
}

/// Why the first row of the options list is an option that the command can leave out while it
/// still needs a bound, or null. Tab writes the first row.
export function offTrack(hint: Hint, parsed: Parsed): string | null {
  const needed = (parsed.action?.phrase.options ?? []).filter(
    (option) => option.required === true && !(option.slot.key in parsed.values)
  );
  const [top] = hint.items;
  if (hint.active !== null || needed.length === 0 || top === undefined) return null;
  if (
    !top.id.startsWith("option-") ||
    needed.some((option) => top.id === `option-${option.slot.key}`)
  )
    return null;

  return `Tab writes "${top.label}" while the command needs ${needed[0]?.words.join(" ")}`;
}

/// Why a slot of a label kind lists nothing and does not say that none is known, or null.
export function silentEmpty(hint: Hint, parsed: Parsed): string | null {
  const key = hint.active?.kind === "slot" ? hint.active.key : null;
  const slot =
    parsed.action === null ? undefined : slotsOf(parsed.action).find((one) => one.key === key);
  const kind = slot?.type.labelKind ?? null;
  const labelled = slot?.type.kind === "address" || (slot?.type.kind === "mint" && kind !== "mint");
  if (slot === undefined || !labelled || kind === null || hint.items.length > 0) return null;

  return hint.header?.hint.includes("is known here") === true
    ? null
    : `the ${slot.label} slot lists no ${kind}, and the header does not say why`;
}

/// Why a slot of another kind than a plain mint, such as a position, offers a plain holding, or null.
export function wrongKind(hint: Hint, parsed: Parsed): string | null {
  const key = hint.active?.kind === "slot" ? hint.active.key : null;
  const slot =
    parsed.action === null ? undefined : slotsOf(parsed.action).find((one) => one.key === key);
  const kind = slot?.type.labelKind ?? null;
  if (slot?.type.kind !== "mint" || kind === null || kind === "mint") return null;

  const held = new Set(parsed.acting.holdings.map((holding) => holding.mint));
  const plain = hint.items.filter((item) => item.mint !== undefined && held.has(item.mint));
  return plain.length === 0
    ? null
    : `the ${slot.label} slot offers ${plain[0]?.label} as a ${kind}`;
}

/// Whether a problem waits for a read whose inputs the person has not typed yet.
export function waitsUnreached(message: string, parsed: Parsed): boolean {
  if (parsed.action === null || !message.includes("waits for the")) return false;

  return unboundLookupInputs(parsed.action, parsed.values).length > 0;
}

/// Why the ghost at the end of a command hides a bound that the command still needs, or null.
export function hiddenBound(hint: Hint, parsed: Parsed): string | null {
  const needed = (parsed.action?.phrase.options ?? []).find(
    (option) => option.required === true && !(option.slot.key in parsed.values)
  );
  const ghost = `${hint.completion}${hint.rest}`;
  if (needed === undefined || (hint.active?.kind === "slot" && hint.active.key === needed.slot.key))
    return null;

  const words = needed.words.join(" ");
  return ghost.includes(words) || hint.items.some((item) => item.word.startsWith(words))
    ? null
    : `the ghost "${ghost}" hides ${words}, which the command needs`;
}

/// Why an empty template slot that the person went past shows no line, or null.
export function silentMissing(parsed: Parsed, lines: readonly string[]): string | null {
  const slots = (parsed.action?.phrase.steps ?? []).flatMap((step) =>
    step.kind === "slot" ? [step] : []
  );
  const lastFilled = slots.map((step) => (parsed.values[step.key] ?? "") !== "").lastIndexOf(true);
  const skipped = slots.filter(
    (step, at) => at < lastFilled && (parsed.values[step.key] ?? "") === ""
  );
  const silent = skipped.find(
    (step) => !lines.some((line) => line.startsWith(`${step.label.toLowerCase()}:`))
  );
  return silent === undefined ? null : `the empty ${silent.label} slot shows no line`;
}

const PROGRAM_LOG = /Program (log|data|return|consumed)|invoke \[\d+\]|custom program error/;
const DOUBLED_PUNCTUATION = /[.,;:!?]\s*[.,;:!?]/;

/// Why a text that the person reads, such as a problem line, a header, a row or the preview, holds
/// something that is not for a person, or null. An address must show as a label or a short form,
/// except one of `written`: a row writes the person's own words back into the command. `keys` are
/// the input and output names of the command's action.
export function rawText(
  text: string,
  keys: readonly string[],
  written: readonly string[] = []
): string | null {
  const words = text.split(/[^\w.@/-]+|\.(?=\s|$)/).filter((word) => word !== "");
  const address = text
    .split(/[^1-9A-HJ-NP-Za-km-z]+/)
    .find((word) => isAddress(word) && !written.includes(word));
  if (address !== undefined) return `names the address ${address} raw`;

  const key = keys.find((name) => /[A-Z]/.test(name) && words.includes(name));
  if (key !== undefined) return `names the input key ${key}`;
  if (/[{}]/.test(text)) return "holds a brace of a template or of JSON";
  if (PROGRAM_LOG.test(text)) return "holds a line of a program log";

  return DOUBLED_PUNCTUATION.test(text) ? "doubles its punctuation" : null;
}
