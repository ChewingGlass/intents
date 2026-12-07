// The problems that the box finds before it asks the service: a value that fails its type, an
// amount above what the acting address holds of a mint it sends, and a required slot left empty.
// Each problem is keyed by its slot, and a nested command's by `<intent key>/<key>`.

import type { SlotStep } from "#/model/grammar";
import {
  amountHolding,
  choicesFor,
  knownMints,
  namesAddress,
  resolvedValue,
  type SlotContext,
} from "./choices";
import type { CommandContext } from "./context";
import { sendsMint, spendsAmount } from "./outflows";
import type { Parsed } from "./parse";

export interface Checked {
  problems: Record<string, string>;
  /// The keys of the required slots that hold nothing yet.
  missing: string[];
}

/// Metaplex stores at most 200 characters of a metadata URI.
const METADATA_URI_LENGTH = 200;
const METADATA_KIND = "metadata";
const DECIMAL = /^(\d+(\.\d*)?|\.\d+)$/;
const WHOLE = /^\d+$/;

/// `amount` in base units of `decimals`, rounded down, or null when it is not a decimal.
export function baseUnits(amount: string, decimals: number): bigint | null {
  if (!DECIMAL.test(amount)) return null;

  const [whole = "0", fraction = ""] = amount.split(".");
  return (
    BigInt(whole || "0") * 10n ** BigInt(decimals) +
    BigInt(fraction.padEnd(decimals, "0").slice(0, decimals) || "0")
  );
}

function amountProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const held = amountHolding(step, slot);
  if (typed.toLowerCase() === "all") return held === undefined ? "all needs a held token" : null;
  if (!DECIMAL.test(typed)) return "an amount is a number, such as 1.5, or all";
  if (held === undefined || !spendsAmount(slot.action, step.key)) return null;

  const wanted = baseUnits(typed, held.decimals);
  return wanted !== null && wanted > BigInt(held.units)
    ? `more than the ${held.amount} ${held.symbol} held`
    : null;
}

/// A mint that an outflow sends must be one the acting address holds. Any other mint may be any
/// token or address.
function mintProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const known = knownMints(slot, step.type.labelKind);
  if (!namesAddress(known, typed)) return `${typed} is no token or mint here`;
  if (!sendsMint(slot.action, step.key)) return null;

  const held = slot.acting.holdings.some((holding) => holding.mint === resolvedValue(known, typed));
  return held ? null : `you hold no ${typed}`;
}

function integerProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const value = resolvedValue(choicesFor(step, slot), typed);
  if (!WHOLE.test(value)) return "a whole number";

  const bits = Number(step.type.base.slice(1));
  return BigInt(value) >= 2n ** BigInt(bits) ? `at most ${2n ** BigInt(bits) - 1n}` : null;
}

function stringProblem(step: SlotStep, typed: string): string | null {
  if (step.type.labelKind !== METADATA_KIND) return null;
  if (!/^https?:\/\/\S+$/.test(typed)) return "a URL, such as https://example.com/token.json";

  return typed.length > METADATA_URI_LENGTH ? `at most ${METADATA_URI_LENGTH} characters` : null;
}

/// What is wrong with one value of a slot, or null.
function oneProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const choices = choicesFor(step, slot);

  switch (step.type.kind) {
    case "mint":
      return mintProblem(step, typed, slot);
    case "address":
      return namesAddress(choices, typed) ? null : `${typed} is no contact or address`;
    case "amount":
      return amountProblem(step, typed, slot);
    case "integer":
      return integerProblem(step, typed, slot);
    case "bool":
      return /^(yes|no)$/i.test(typed) ? null : "yes or no";
    case "string":
      return stringProblem(step, typed);
    case "implementation":
      return choices.some((choice) => choice.value === resolvedValue(choices, typed))
        ? null
        : `${typed} does not run it`;
    case "intent":
      return null;
  }
}

/// What is wrong with a slot's typed value, or with the first wrong value of a list, or null.
export function valueProblem(step: SlotStep, typed: string, slot: SlotContext): string | null {
  const parts = step.type.list ? typed.split(",").map((part) => part.trim()) : [typed];
  const problems = parts.filter((part) => part !== "").map((part) => oneProblem(step, part, slot));
  return problems.find((problem) => problem !== null) ?? null;
}

function prefixedChecks(checked: Checked, key: string): Checked {
  return {
    problems: Object.fromEntries(
      Object.entries(checked.problems).map(([inner, problem]) => [`${key}/${inner}`, problem])
    ),
    missing: checked.missing.map((inner) => `${key}/${inner}`),
  };
}

export function checked(parsed: Parsed, context: CommandContext): Checked {
  const { action } = parsed;
  if (action === null) return { problems: {}, missing: [] };

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const slots = [
    ...action.phrase.steps.flatMap((step) => (step.kind === "slot" ? [step] : [])),
    ...action.phrase.options.map((option) => option.slot),
  ];
  const typed = slots.flatMap((step) => {
    const value = parsed.values[step.key] ?? "";
    const problem = value === "" ? null : valueProblem(step, value, slot);
    return problem === null ? [] : [[step.key, problem] as const];
  });
  const required = action.phrase.steps.flatMap((step) =>
    step.kind === "slot" && step.type.kind !== "intent" ? [step.key] : []
  );
  const requiredOptions = action.phrase.options
    .filter((option) => option.required)
    .map((option) => option.slot.key);
  const missing = [...required, ...requiredOptions].filter(
    (key) => (parsed.values[key] ?? "") === ""
  );
  const intent = action.phrase.steps.find(
    (step) => step.kind === "slot" && step.type.kind === "intent"
  );
  const inner =
    parsed.nested === null
      ? null
      : prefixedChecks(checked(parsed.nested.parsed, context), parsed.nested.key);
  const intentMissing =
    intent?.kind === "slot" && (parsed.nested?.parsed.action ?? null) === null ? [intent.key] : [];

  return {
    problems: { ...Object.fromEntries(typed), ...inner?.problems },
    missing: [...missing, ...intentMissing, ...(inner?.missing ?? [])],
  };
}

export function isComplete(result: Checked): boolean {
  return result.missing.length === 0 && Object.keys(result.problems).length === 0;
}
