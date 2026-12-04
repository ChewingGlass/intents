// An action's command grammar, derived from its interface's display (packages/sdp-intents/DESIGN.md).
// The leading words are the verb, and the words between inputs are fillers. An input that the page
// fills, or that the action does not take, leaves with the words that introduce it. A display that
// starts with an input has no verb, so its action is not offered as a typed command.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import type { Action } from "@/data";
import { capitalized, type Input, pageDefaultOf, pageFillOf, words } from "@/generic";
import { providerLabel } from "@/providers";
import type { Modifier, PageSlot, Phrase, SlotKind, SlotStep, Step, Target } from "./grammar";

const REFERENCE = /\{(inputs|outputs)\.(\w+)\}/g;
const ARTICLES = new Set(["the", "a", "an"]);

/// What an input holds, by its name, its label kind or its type. The names are the page's own
/// resolvers: a validator, a stake account and a proposal's index.
const BY_NAME: Partial<Record<string, SlotKind>> = {
  validator: "stakeWith",
  stakeAccount: "position",
  transactionIndex: "proposal",
  name: "name",
  symbol: "symbol",
};
const BY_LABEL_KIND: Partial<Record<string, SlotKind>> = {
  vault: "provider",
  pool: "provider",
  mint: "token",
};

export function holdsOf(input: Input): SlotKind {
  const named = BY_NAME[input.name] ?? BY_LABEL_KIND[input.labelKind ?? ""];
  if (named !== undefined) return named;

  const type = typeof input.type === "string" ? input.type : input.type.array;
  if (/^[ui]\d+$/.test(type)) return input.display?.amount === undefined ? "integer" : "amount";

  switch (type) {
    case "mint":
      return "token";
    case "address":
      return "recipient";
    case "bool":
      return "flag";
    case "string":
      return "text";
    default:
      return "list";
  }
}

const HINTS: Record<SlotKind, string> = {
  amount: "a number",
  token: "a token",
  recipient: "contact or address",
  stakeWith: "where the SOL is staked",
  position: "one of your stakes",
  proposal: "an open proposal, by its number",
  provider: "where it runs",
  name: "any text, in quotes if it has spaces",
  symbol: "2 to 10 letters or digits",
  text: "any text, in quotes if it has spaces",
  integer: "a whole number",
  flag: "yes or no",
  list: "values, separated by commas",
};

/// The page slot a curated action fills with what an input holds. A second token is the one a
/// swap receives, and other free text is a label.
function pageSlotOf(holds: SlotKind, used: ReadonlySet<string>): PageSlot | null {
  switch (holds) {
    case "token":
      return used.has("token") ? "toToken" : "token";
    case "amount":
    case "recipient":
    case "stakeWith":
    case "position":
    case "proposal":
    case "provider":
    case "name":
    case "symbol":
      return holds;
    case "text":
      return "label";
    case "integer":
    case "flag":
    case "list":
      return null;
  }
}

function labelOf(holds: SlotKind, target: Target, input: Input | null, action: Action): string {
  const named = input === null ? "" : capitalized(words(input.name));
  if ("input" in target) return named;
  if (target.page === "toToken") return "Token to receive";
  if (target.page === "provider") return input === null ? providerLabel(action) : named;
  if (target.page === "recipient" && input?.name !== "to") return named;
  return capitalized(words(holds === "stakeWith" ? "validatorOrPool" : target.page));
}

/// The slot an input fills, or null when the page fills it or the action does not take it.
function slotFor(input: Input, action: Action, used: ReadonlySet<string>): SlotStep | null {
  const holds = holdsOf(input);
  const page = action.id === "generic" ? null : pageSlotOf(holds, used);
  const target: Target | null =
    action.id === "generic"
      ? action.fields.some((field) => field.name === input.name)
        ? { input: input.name }
        : null
      : page !== null && action.slots.includes(page)
        ? { page }
        : null;
  if (target === null || used.has(targetKey(target))) return null;

  return {
    kind: "slot",
    holds,
    target,
    label: labelOf(holds, target, input, action),
    hint: HINTS[holds],
  };
}

export const targetKey = (target: Target) =>
  "page" in target ? target.page : `input:${target.input}`;

type Piece =
  | { kind: "text"; text: string }
  | { kind: "slot"; step: SlotStep }
  | { kind: "dropped" };

/// The display as text, slots and dropped inputs. An intent input reads as the display of the
/// interface it holds, `nested`.
function piecesOf(
  definition: InterfaceDefinition,
  action: Action,
  used: Set<string>,
  nested: InterfaceDefinition | null
): Piece[] {
  const parts = definition.display.split(REFERENCE);
  return parts.flatMap((part, index): Piece[] => {
    const role = index % 3;
    if (role === 0) return [{ kind: "text", text: part }];
    if (role === 1) return [];

    const input =
      parts[index - 1] === "inputs" ? definition.inputs.find((i) => i.name === part) : undefined;
    if (input === undefined || pageFillOf(input, definition) !== null) return [{ kind: "dropped" }];
    if (input.type === "intent")
      return nested === null ? [{ kind: "dropped" }] : piecesOf(nested, action, used, null);

    const step = slotFor(input, action, used);
    if (step === null) return [{ kind: "dropped" }];

    used.add(targetKey(step.target));
    return [{ kind: "slot", step }];
  });
}

const wordsIn = (text: string) =>
  text
    .toLowerCase()
    .replace(/[():;,.]/g, " ")
    .split(/\s+/)
    .filter((word) => word !== "" && !ARTICLES.has(word));

/// The slots the action takes that the display does not name: a provider, which the box asks for
/// after "via", and a generic action's required fields.
function appended(action: Action, used: ReadonlySet<string>): Step[] {
  if (action.id === "generic") {
    return action.fields
      .filter((field) => !field.optional && !used.has(`input:${field.name}`))
      .map((field) => ({
        kind: "slot",
        holds: field.kind === "address" ? "recipient" : field.kind === "flag" ? "flag" : "text",
        target: { input: field.name },
        label: field.label,
        hint: HINTS.text,
      }));
  }

  if (!action.slots.includes("provider") || used.has("provider")) return [];

  const target: Target = { page: "provider" };
  const label = labelOf("provider", target, null, action);
  return [
    { kind: "word", words: ["via"] },
    { kind: "slot", holds: "provider", target, label, hint: HINTS.provider },
  ];
}

/// What the page sends for a modifier the command leaves out, as the list shows it.
function fallbackOf(input: Input): string {
  const fallback = pageDefaultOf(input);
  if (fallback === null) return "none";
  return "value" in fallback
    ? fallback.value
    : fallback.fill === "vault"
      ? "your vault"
      : "the page's";
}

/// The inputs a command may set after its template: an optional input, or one with a page
/// default, that the display does not name and that no slot of the action already fills.
function modifiersOf(
  definition: InterfaceDefinition,
  action: Action,
  used: ReadonlySet<string>
): Modifier[] {
  const named = new Set([...definition.display.matchAll(REFERENCE)].map((match) => match[2]));
  return definition.inputs.flatMap((input): Modifier[] => {
    const holds = holdsOf(input);
    const settable = input.optional === true || pageDefaultOf(input) !== null;
    const page = pageSlotOf(holds, used);
    const covered =
      action.id === "generic"
        ? !action.fields.some((field) => field.name === input.name)
        : page !== null && action.slots.includes(page);
    if (!settable || covered || named.has(input.name) || pageFillOf(input, definition) !== null) {
      return [];
    }

    const none = input.optional === true && holds === "recipient" ? ", or none" : "";
    const label = capitalized(words(input.name));
    const slot: SlotStep = {
      kind: "slot",
      holds,
      target: { input: input.name },
      label,
      hint: `${HINTS[holds]}${none}`,
    };
    return [{ words: wordsIn(words(input.name)), slot, fallback: fallbackOf(input) }];
  });
}

/// The grammar of `action` from its interface's display, or null when the display has no verb.
export function grammarOf(
  definition: InterfaceDefinition,
  action: Action,
  nested: InterfaceDefinition | null = null
): Phrase | null {
  const pieces = piecesOf(definition, action, new Set(), nested);
  const kept = pieces.filter(
    (piece, index) =>
      piece.kind === "slot" ||
      (piece.kind === "text" && (index === 0 || pieces[index + 1]?.kind !== "dropped"))
  );
  const lastSlot = kept.map((piece) => piece.kind === "slot").lastIndexOf(true);
  const [lead, ...rest] = kept.slice(0, lastSlot + 1);
  const verb = lead?.kind === "text" ? wordsIn(lead.text) : [];
  if (verb.length === 0) return null;

  const steps = rest.flatMap((piece): Step[] =>
    piece.kind === "slot"
      ? [piece.step]
      : piece.kind === "text"
        ? wordsIn(piece.text).map((word) => ({ kind: "word", words: [word] }))
        : []
  );
  const used = new Set(
    steps.flatMap((step) => (step.kind === "slot" ? [targetKey(step.target)] : []))
  );

  return {
    verbs: [verb.join(" ")],
    steps: [...steps, ...appended(action, used)],
    options: modifiersOf(definition, action, used),
  };
}
