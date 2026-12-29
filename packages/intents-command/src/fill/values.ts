// Typed text as the JSON value that an intent input takes, from the slot's type only. An amount goes
// as a decimal, which the service converts with its mint's decimals, or `all` as the held base units.
// An amount that reads an earlier intent goes as the least that the intent adds. The preparation
// puts the reference in its place once no read needs a number.

import { parseDecimal, parseWhole } from "@intents/client/decimal";
import type { BoundValue } from "@intents/client/service";
import { chainedAmount, choicesFor, resolvedValue, type SlotContext } from "#/choices";
import { durationIn, durationUnit } from "#/model/durations";
import type { SlotStep } from "#/model/grammar";
import type { SlotType } from "#/model/slot-type";

const SYSTEM_PROGRAM = "11111111111111111111111111111111";

/// Integers up to 32 bits go as JSON numbers, and wider ones as strings that keep every digit.
function integer(type: SlotType, text: string): number | string {
  const unit = durationUnit(type.labelKind);
  const duration = unit === null ? null : durationIn(text, unit);
  const whole = parseWhole(duration === null ? text : duration.toString());
  if (whole.kind !== "valid") return text;

  return Number(type.base.slice(1)) <= 32 ? Number(whole.text) : whole.text;
}

/// An amount as the service takes it. Text that is no decimal goes on as typed, so that a check
/// names it. Typed `0.` goes as `0`, and `.5` as `0.5`.
function decimalOf(text: string): { decimal: string } {
  const parsed = parseDecimal(text);
  return { decimal: parsed.kind === "valid" ? parsed.text : text };
}

function amountOf(step: SlotStep, text: string, slot: SlotContext): unknown {
  const source = chainedAmount(step, text, slot);
  if (source !== undefined) return source.minimum;

  return text.toLowerCase() === "all"
    ? resolvedValue(choicesFor(step, slot), text)
    : decimalOf(text);
}

function one(step: SlotStep, text: string, slot: SlotContext): unknown {
  const choices = () => choicesFor(step, slot);

  switch (step.type.kind) {
    case "mint":
    case "address":
      return resolvedValue(choices(), text);
    case "amount":
      return amountOf(step, text, slot);
    case "integer":
      return integer(step.type, resolvedValue(choices(), text));
    case "bool":
      return text.toLowerCase() === "yes";
    case "string":
      return resolvedValue(choices(), text);
    case "intent":
    case "implementation":
      return text;
  }
}

/// The value of typed text. An empty text is no value.
export function typedValue(step: SlotStep, text: string, slot: SlotContext): unknown {
  if (text === "") return null;
  if (!step.type.list) return one(step, text, slot);

  // A named group of a text list, such as "sends", stands for several values, joined by commas.
  return text
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part !== "")
    .flatMap((part) => {
      const value = one(step, part, slot);

      return step.type.kind === "string" && typeof value === "string" ? value.split(",") : [value];
    });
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
