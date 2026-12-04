// The command grammar's types, and each action's grammar as `grammarOf` derives it from the
// interface's display. The parser, the suggestions, the ghost text and the slot chips read it.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import {
  type Action,
  type ActionId,
  actionOf,
  isOffered,
  type Slots,
  type WalletState,
  withoutVersion,
} from "@/data";
import { grammarOf } from "./derive";

/// Where the person acts: their own vault, or one multisig they belong to, by its name.
export type Scope = { kind: "wallet" } | { kind: "multisig"; name: string };

/// An action that a card, a position or a proposal starts, with the slots it fills.
export interface StartedAction {
  id: string;
  label: string;
  action: Action;
  slots: Partial<Slots>;
}

/// A page slot that a curated command fills. The multisig slot comes from the scope.
export type PageSlot =
  | "amount"
  | "token"
  | "toToken"
  | "recipient"
  | "stakeWith"
  | "provider"
  | "position"
  | "proposal"
  | "name"
  | "symbol"
  | "label";

/// What a slot holds, which picks its suggestions and how a word matches it.
export type SlotKind =
  | "amount"
  | "token"
  | "recipient"
  | "stakeWith"
  | "position"
  | "proposal"
  | "provider"
  | "name"
  | "symbol"
  | "text"
  | "integer"
  | "flag"
  | "list";

/// Where a slot's value goes: a curated action's page slot, or a generic action's input.
export type Target = { page: PageSlot } | { input: string };

export interface SlotStep {
  kind: "slot";
  holds: SlotKind;
  target: Target;
  label: string;
  hint: string;
}

/// A filler word, which the box writes, or a slot.
export type Step = { kind: "word"; words: string[] } | SlotStep;

/// The phrase that starts an action, and the steps after it.
/// An input that a command may set after its template, by the words of its name, as in "freeze
/// authority none". `fallback` names what the page sends when the command leaves it out.
export interface Modifier {
  words: string[];
  slot: SlotStep;
  fallback: string;
}

export interface Phrase {
  verbs: string[];
  steps: Step[];
  options: Modifier[];
}

/// The curated actions each scope offers, in the order the verbs list them.
export const SCOPE_ACTIONS: Record<Scope["kind"], ActionId[]> = {
  wallet: [
    "send",
    "contact",
    "swap",
    "stake",
    "unstake",
    "deposit",
    "withdraw",
    "createToken",
    "mintToken",
    "launch",
    "mint",
  ],
  multisig: ["propose", "approve", "execute", "addMember"],
};

/// The interface whose display a curated action's intent input holds: a proposal pays out.
const WRAPS: Partial<Record<ActionId, string>> = { propose: "chewing.glass/token.transfer" };

const phrases = new WeakMap<InterfaceDefinition, Map<string, Phrase | null>>();

/// The action's grammar, from its interface's display, or null until the page reads the
/// definition or when the display has no verb.
export function phraseOf(action: Action, wallet: WalletState): Phrase | null {
  const definitions = wallet.offered?.definitions;
  const definition = definitions?.get(withoutVersion(action.interface));
  if (definition === undefined) return null;

  const known = phrases.get(definition) ?? new Map<string, Phrase | null>();
  phrases.set(definition, known);
  const key = `${action.id}:${action.interface}`;
  const cached = known.get(key);
  if (cached !== undefined) return cached;

  const wraps = action.id === "generic" ? undefined : WRAPS[action.id];
  const phrase = grammarOf(definition, action, definitions?.get(wraps ?? "") ?? null);
  known.set(key, phrase);
  return phrase;
}

/// The actions a scope offers as typed commands. Minting more needs a token whose mint authority
/// is the vault, and unstaking needs a stake.
export function actionsIn(wallet: WalletState, scope: Scope): Action[] {
  const curated = SCOPE_ACTIONS[scope.kind]
    .map(actionOf)
    .filter((action) => isOffered(wallet, action.interface, "interface"))
    .filter((action) => action.id !== "mintToken" || wallet.mintable.length > 0)
    .filter((action) => action.id !== "unstake" || wallet.stakes.length > 0);
  const generic = (wallet.offered?.generic ?? []).filter((action) => action.scope === scope.kind);

  return [...curated, ...generic].filter((action) => phraseOf(action, wallet) !== null);
}

/// The noun of an interface: the first part of its name, such as "token" in token.mint.
const nounOf = (action: Action) =>
  withoutVersion(action.interface).split("/")[1]?.split(".")[0] ?? "";

/// The action's verb phrases. A phrase that starts another offered action's phrase, as "mint"
/// starts "mint collectible", takes the noun of its interface: "mint token".
export function verbsOf(action: Action, wallet: WalletState, scope: Scope): string[] {
  const own = phraseOf(action, wallet)?.verbs ?? [];
  const others = actionsIn(wallet, scope)
    .filter((other) => other !== action)
    .flatMap((other) => phraseOf(other, wallet)?.verbs ?? []);
  return own.map((verb) =>
    others.some((other) => other.startsWith(`${verb} `)) ? `${verb} ${nounOf(action)}` : verb
  );
}

export function stepsOf(action: Action, wallet: WalletState): Step[] {
  return phraseOf(action, wallet)?.steps ?? [];
}

export function optionsOf(action: Action, wallet: WalletState): Modifier[] {
  return phraseOf(action, wallet)?.options ?? [];
}

/// Whether the slots hold a value for the target. A modifier set to "none" holds "".
export function isSet(slots: Slots, target: Target): boolean {
  return "page" in target ? slots[target.page] !== "" : target.input in slots.values;
}

/// A slot's value in the slots.
export function valueAt(slots: Slots, target: Target): string {
  return "page" in target ? slots[target.page] : (slots.values[target.input] ?? "");
}

export function withValue(slots: Slots, target: Target, value: string): Slots {
  return "page" in target
    ? { ...slots, [target.page]: value }
    : { ...slots, values: { ...slots.values, [target.input]: value } };
}

/// A slot's placeholder in the ghost text, such as `<recipient>`.
export const placeholder = (label: string) => `<${label.toLowerCase()}>`;

/// The filler words that run from `from` up to the next slot, as the box writes them.
export function fillersFrom(steps: Step[], from: number): string[] {
  const end = steps.findIndex((step, index) => index >= from && step.kind === "slot");
  return steps
    .slice(from, end === -1 ? steps.length : end)
    .flatMap((step) => (step.kind === "word" ? step.words.slice(0, 1) : []));
}
