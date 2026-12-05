// Typed text as the JSON value that an intent input takes, from the slot's type only. An amount goes
// as a decimal, which the service converts with its mint's decimals, or `all` as the held base units.

import type { BoundValue } from "@sdp/intents-client/service";

import { choicesFor, resolvedValue, type SlotContext } from "@/command/choices";
import type { SlotStep } from "@/model/grammar";
import type { SlotType } from "@/model/slot-type";

const SYSTEM_PROGRAM = "11111111111111111111111111111111";

/// Integers up to 32 bits go as JSON numbers, and wider ones as strings that keep every digit.
function integer(type: SlotType, text: string): number | string {
  return Number(type.base.slice(1)) <= 32 ? Number(text) : text;
}

function one(step: SlotStep, text: string, slot: SlotContext): unknown {
  const choices = () => choicesFor(step, slot);

  switch (step.type.kind) {
    case "mint":
    case "address":
      return resolvedValue(choices(), text);
    case "amount":
      return text.toLowerCase() === "all" ? resolvedValue(choices(), text) : { decimal: text };
    case "integer":
      return integer(step.type, resolvedValue(choices(), text));
    case "bool":
      return text.toLowerCase() === "yes";
    case "string":
    case "intent":
    case "implementation":
      return text;
  }
}

/// The value of typed text. An empty text is no value.
export function typedValue(step: SlotStep, text: string, slot: SlotContext): unknown {
  if (text === "") return null;
  if (!step.type.list) return one(step, text, slot);

  return text
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part !== "")
    .map((part) => one(step, part, slot));
}

/// A literal that a definition states, such as a default, in the JSON form of its type.
export function literalValue(type: SlotType, value: BoundValue): unknown {
  if (Array.isArray(value) || typeof value !== "string") return value;

  switch (type.kind) {
    case "integer":
    case "amount":
      return integer(type, value);
    case "bool":
      return value === "true";
    case "mint":
    case "address":
    case "string":
    case "intent":
    case "implementation":
      return value;
  }
}

/// A value that stands in for a read's output until the read runs. No `applies` check reads one.
export function placeholderValue(type: SlotType): unknown {
  switch (type.kind) {
    case "integer":
    case "amount":
      return integer(type, "0");
    case "mint":
    case "address":
      return SYSTEM_PROGRAM;
    case "bool":
      return false;
    case "string":
    case "intent":
    case "implementation":
      return "";
  }
}
