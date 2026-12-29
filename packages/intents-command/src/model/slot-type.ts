// What a slot holds, from an input's type, label kind and name only. The kind picks the suggestions, how a
// typed word matches, the problems, and how the value goes into the intent.

import type { AmountDisplay } from "@intents/client/service";
import { durationUnit } from "./durations";
import type { Input } from "./inputs";
import { namedValues, namesText, SCOPE_LOCK_KIND } from "./named-values";

export type SlotKind =
  | "mint"
  | "address"
  | "amount"
  | "integer"
  | "string"
  | "bool"
  | "intent"
  | "implementation";

export interface SlotType {
  kind: SlotKind;
  /// An array input takes a list, separated by commas.
  list: boolean;
  /// The base type, such as `u16`, which sets how an integer is sent.
  base: string;
  labelKind: string | null;
  /// What places an amount's decimal point: a mint or a decimals input, by reference.
  unit: AmountDisplay | null;
}

/// The label kind of a slot that takes a wallet's scope.
export const OWN_SCOPE_KIND = "scope";
export const VECTOR_ACCOUNT_KIND = "vector";

/// The label kind of a slot that takes rules that a scope holds.
export const SCOPE_RULE_KIND = "scope.rule";

const INTEGER = /^[ui](8|16|32|64|128)$/;

export const IMPLEMENTATION_TYPE: SlotType = {
  kind: "implementation",
  list: false,
  base: "string",
  labelKind: null,
  unit: null,
};

function kindOf(base: string, unit: AmountDisplay | null): SlotKind | null {
  if (INTEGER.test(base)) return unit === null ? "integer" : "amount";

  switch (base) {
    case "mint":
      return "mint";
    case "address":
      return "address";
    case "string":
      return "string";
    case "bool":
      return "bool";
    case "intent":
      return "intent";
    default:
      return null;
  }
}

/// The kind of account that an address input takes when its definition states no label kind. No
/// label of the book and no vault is an account of these kinds.
const KIND_BY_NAME: ReadonlyMap<string, string> = new Map([
  ["scope", OWN_SCOPE_KIND],
  ["follows", "scope.followed"],
  ["vector", VECTOR_ACCOUNT_KIND],
  ["verifier", "program.verifier"],
  ["key", "key"],
  ["nonce", "nonce"],
  ["program", "program"],
  ["buffer", "program.buffer"],
  ["idlBuffer", "program.buffer"],
  ["config", "guard.config"],
  ["digest", "digest"],
]);

const TEXT_KIND_BY_NAME: ReadonlyMap<string, string> = new Map([
  ["lock", SCOPE_LOCK_KIND],
  ["remove", SCOPE_RULE_KIND],
]);

function kindByName(kind: SlotKind, name: string): string | null {
  switch (kind) {
    case "address":
      return KIND_BY_NAME.get(name) ?? null;
    case "string":
      return TEXT_KIND_BY_NAME.get(name) ?? null;
    case "mint":
    case "amount":
    case "integer":
    case "bool":
    case "intent":
    case "implementation":
      return null;
  }
}

type TypedInput = Pick<Input, "name" | "type" | "labelKind" | "display">;

/// The slot type of an input, or null for a type that a person cannot type, such as bytes.
export function slotTypeOf(input: TypedInput): SlotType | null {
  const list = typeof input.type !== "string";
  const base = typeof input.type === "string" ? input.type : input.type.array;
  const unit = input.display?.amount ?? null;
  const kind = kindOf(base, unit);
  if (kind === null || (list && kind === "intent")) return null;

  return { kind, list, base, labelKind: input.labelKind ?? kindByName(kind, input.name), unit };
}

/// What a slot asks for, as the list's header says it.
export function hintOf(type: SlotType): string {
  if (durationUnit(type.labelKind) !== null) return "a time, such as 3 days, 2 hours or 90 seconds";

  const fixed = namedValues(type.labelKind);
  if (fixed.length > 0) return namesText(fixed);

  const labelled = type.kind === "address" && type.labelKind !== null;
  const one = labelled ? "an address" : HINTS[type.kind];
  return type.list ? `${one}, or several separated by commas` : one;
}

const HINTS: Record<SlotKind, string> = {
  mint: "a token",
  address: "a label or an address",
  amount: "a number, or all",
  integer: "a whole number",
  string: "any text, in quotes if it has spaces",
  bool: "yes or no",
  intent: "a command",
  implementation: "which route runs it",
};
