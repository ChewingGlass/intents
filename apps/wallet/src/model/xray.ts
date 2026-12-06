// What the X-ray (`XRay.tsx`) says about one command: each input with where its value came from,
// each `applies` check as a sentence, and the onchain check that covers each guarantee. It reads
// only the definitions and the plan, so no action has words of its own here.

import type {
  AppliesCheck,
  InterfaceDefinition,
  InterfaceInput,
  PostCondition,
} from "@sdp/intents-client/service";

import { isAddress } from "@/addresses";
import { unitsText } from "@/tokens";
import { referencedInput, roleOf, words } from "./inputs";

/// How the X-ray names an address, and the decimals of a mint when the page knows them.
export interface Naming {
  name: (address: string) => string;
  decimals: (mint: string) => number | null;
}

export interface InputRow {
  name: string;
  value: string;
  /// Where the value came from when the person did not state it, such as "from the quote read".
  source: string | null;
}

type Inputs = Readonly<Record<string, unknown>>;

const UNITS = /^\d+$/;

/// The decimals that an amount input's display names: a mint's, or another input's value.
function displayDecimals(input: InterfaceInput, inputs: Inputs, naming: Naming): number | null {
  const display = input.display?.amount;
  if (display === undefined) return null;

  const reference = referencedInput("mint" in display ? display.mint : display.decimals);
  const value = reference === null ? undefined : inputs[reference];
  if ("decimals" in display) return typeof value === "number" ? value : Number(value ?? Number.NaN);

  return typeof value === "string" ? naming.decimals(value) : null;
}

function valueText(input: InterfaceInput, value: unknown, inputs: Inputs, naming: Naming): string {
  if (value === null || value === undefined) return "none";
  if (Array.isArray(value))
    return value.map((entry) => valueText(input, entry, inputs, naming)).join(", ");
  if (typeof value === "object" && "decimal" in value) return String(value.decimal);
  if (typeof value === "object" && "interface" in value)
    return `an intent of ${String(value.interface)}`;
  if (typeof value !== "string") return JSON.stringify(value);
  if (isAddress(value)) return naming.name(value);

  const decimals = displayDecimals(input, inputs, naming);
  return UNITS.test(value) && decimals !== null && Number.isInteger(decimals)
    ? unitsText(BigInt(value), decimals)
    : value;
}

function sourceOf(input: InterfaceInput): string | null {
  const role = roleOf(input);
  switch (role.kind) {
    case "read":
      return `from the ${words(role.read)} read`;
    case "acting":
      return "signs";
    case "newKey":
      return "a new key";
    case "option":
    case "stated":
      return null;
  }
}

/// Each input of the interface that the intent holds, in the interface's order.
export function inputRows(
  definition: Pick<InterfaceDefinition, "inputs">,
  inputs: Inputs,
  naming: Naming
): InputRow[] {
  return definition.inputs
    .filter((input) => input.name in inputs)
    .map((input) => ({
      name: input.name,
      value: valueText(input, inputs[input.name], inputs, naming),
      source: sourceOf(input),
    }));
}

/// `{inputs.sell}` as "sell".
function subject(reference: string): string {
  return referencedInput(reference) ?? reference;
}

/// One `applies` check as a sentence, such as "sell is SOL". A bound is in base units.
export function appliesText(check: AppliesCheck, naming: Naming): string {
  if ("account" in check)
    return `${subject(check.account)} is an account that ${naming.name(check.owner)} owns`;

  const input = subject(check.value);
  if ("present" in check) return check.present ? `${input} is set` : `${input} is not set`;
  if ("equals" in check) return `${input} is ${naming.name(check.equals)}`;
  if ("notEquals" in check) return `${input} is not ${naming.name(check.notEquals)}`;
  if ("atLeast" in check) return `${input} is at least ${check.atLeast} base units`;

  return `${input} is at most ${check.atMost} base units`;
}

/// `rebuild`: the registry builds the instructions again and refuses any difference, which keeps
/// what they call. `afterRun`: the registry records the bounded values before the run, and
/// `assert_intent` compares the accounts with that record after it.
export type Coverage = "rebuild" | "afterRun";

export interface CoveredGuarantee {
  sentence: string;
  /// The index of its postcondition: the interface's first, then the implementation's.
  condition: number;
  coverage: Coverage;
}

function coverageOf(condition: PostCondition): Coverage {
  return "invokesOnly" in condition ? "rebuild" : "afterRun";
}

/// The spec words one sentence for each postcondition, in this order. A text whose sentences do not
/// line up with the postconditions, such as one with several intents, gives null.
export function coveredGuarantees(
  sentences: readonly string[],
  conditions: readonly PostCondition[]
): CoveredGuarantee[] | null {
  if (sentences.length !== conditions.length) return null;

  return conditions.map((condition, index) => ({
    sentence: sentences[index] ?? "",
    condition: index,
    coverage: coverageOf(condition),
  }));
}

function inline(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(inline).join(", ")}]`;
  if (typeof value !== "object" || value === null) return JSON.stringify(value);

  const fields = Object.entries(value).map(
    ([key, entry]) => `${JSON.stringify(key)}: ${inline(entry)}`
  );
  return fields.length === 0 ? "{}" : `{ ${fields.join(", ")} }`;
}

/// JSON with one key of the object, and one entry of each array, on a line.
export function compactJson(value: Readonly<Record<string, unknown>>): string {
  const field = ([key, entry]: [string, unknown]) => {
    const text = Array.isArray(entry)
      ? entry.length === 0
        ? "[]"
        : `[\n${entry.map((item) => `    ${inline(item)}`).join(",\n")}\n  ]`
      : inline(entry);
    return `  ${JSON.stringify(key)}: ${text}`;
  };

  return `{\n${Object.entries(value).map(field).join(",\n")}\n}`;
}
