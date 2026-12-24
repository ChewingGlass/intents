// A scope entry's limits, written from the input names and types of the interface that the entry
// limits. The registry stores each limit by the SHA-256 of the input name, so the interface supplies
// the name and the type that make the limit readable.

import { base58 } from "@intents/client/encoding";
import type { InterfaceDefinition } from "@intents/client/service";

import { implementationDocument, interfaceDocuments, registryListing } from "@/devnet/documents";
import type { RawLimit } from "@/devnet/scope";

const OPERATORS = ["=", "<", "<=", ">", ">=", "in label book"] as const;
/// `ScopeOp::InLabelBook`, whose value is zero.
export const IN_LABEL_BOOK = 5;
const SOL_MINT = "11111111111111111111111111111111";
const SOL_DECIMALS = 9;

type InterfaceInput = InterfaceDefinition["inputs"][number];

interface IntegerType {
  bytes: number;
  signed: boolean;
}

const BASE_TYPES: Readonly<Record<number, IntegerType>> = {
  1: { bytes: 1, signed: false },
  2: { bytes: 2, signed: false },
  3: { bytes: 4, signed: false },
  4: { bytes: 8, signed: false },
  5: { bytes: 16, signed: false },
  6: { bytes: 1, signed: true },
  7: { bytes: 2, signed: true },
  8: { bytes: 4, signed: true },
  9: { bytes: 8, signed: true },
  10: { bytes: 16, signed: true },
};

const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

async function sha256(text: string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
}

/// The inputs of `definition` by the hex of the SHA-256 of their names.
export async function inputsByHash(
  definition: InterfaceDefinition
): Promise<Map<string, InterfaceInput>> {
  const hashed = await Promise.all(
    definition.inputs.map(async (input) => [hex(await sha256(input.name)), input] as const)
  );

  return new Map(hashed);
}

function integerOf(value: Uint8Array, type: IntegerType): bigint {
  const bytes = value.subarray(0, type.bytes);
  const unsigned = bytes.reduceRight((total, byte) => (total << 8n) | BigInt(byte), 0n);
  const range = 1n << BigInt(type.bytes * 8);

  return type.signed && unsigned >= range / 2n ? unsigned - range : unsigned;
}

/// A whole number of base units with `decimals` places, without trailing zeros.
export function withDecimals(units: bigint, decimals: number): string {
  if (decimals === 0) return units.toString();

  const scale = 10n ** BigInt(decimals);
  const fraction = (units % scale).toString().padStart(decimals, "0").replace(/0+$/, "");

  return fraction === "" ? (units / scale).toString() : `${units / scale}.${fraction}`;
}

/// The decimals of the amount that `input` holds, when its interface names them or the entry
/// fixes the mint to SOL.
function decimalsOf(
  input: InterfaceInput,
  limits: readonly RawLimit[],
  named: ReadonlyMap<string, InterfaceInput>
): number | null {
  const amount = input.display?.amount;
  if (amount === undefined) return null;
  if ("decimals" in amount) return Number(amount.decimals);
  if (amount.mint === SOL_MINT) return SOL_DECIMALS;

  const mintInput = [...named.entries()].find(([, candidate]) => candidate.name === amount.mint);
  const fixed = limits.find((limit) => limit.op === 0 && hex(limit.input) === mintInput?.[0]);

  return fixed !== undefined && base58(fixed.value) === SOL_MINT ? SOL_DECIMALS : null;
}

function valueText(limit: RawLimit, input: InterfaceInput, decimals: number | null): string {
  const { array, baseType: base } = limit;
  const integer = array ? undefined : BASE_TYPES[base];
  if (integer !== undefined) {
    const units = integerOf(limit.value, integer);

    return decimals === null ? units.toString() : withDecimals(units, decimals);
  }

  if (!array && base === 11) return limit.value[0] === 1 ? "true" : "false";
  if (!array && (base === 12 || base === 13)) return base58(limit.value);

  return `the hash ${hex(limit.value).slice(0, 16)} of a ${typeof input.type === "string" ? input.type : "list"}`;
}

/// Each limit as `name op value`, such as `amount <= 1.5`, or `recipient in label book`. A limit
/// whose input the interface lacks reads as its input hash, so a limit is never hidden.
export function describeLimits(
  limits: readonly RawLimit[],
  inputs: ReadonlyMap<string, InterfaceInput>
): string[] {
  return limits.map((limit) => {
    const input = inputs.get(hex(limit.input));
    const operator = OPERATORS[limit.op] ?? "?";
    const name = input?.name ?? `input ${hex(limit.input).slice(0, 8)}`;
    if (limit.op === IN_LABEL_BOOK) return `${name} ${operator}`;
    if (input === undefined) return `${name} ${operator} ${hex(limit.value).slice(0, 16)}`;

    return `${input.name} ${operator} ${valueText(limit, input, decimalsOf(input, limits, inputs))}`;
  });
}

/// The interface that the rule `interface:<id>@^<major>` or `impl:<id>@<version>` names.
async function interfaceOf(rule: string): Promise<InterfaceDefinition | null> {
  const [kind, reference] = rule.split(":", 2);
  const [id, version] = (reference ?? "").split("@");
  if (id === undefined) return null;

  const named =
    kind === "impl" && version !== undefined
      ? (await implementationDocument(id, version)).implements.split("@")[0]
      : id;
  const listing = await registryListing();
  const entry = listing.interfaces.find((candidate) => candidate.id === named);
  if (kind !== "interface" && kind !== "impl") return null;
  if (entry === undefined || entry.shown === null) return null;

  const [definition] = await interfaceDocuments(
    [`${named}@${entry.shown}`],
    listing.organizations.map((organization) => organization.name)
  );

  return definition ?? null;
}

/// The limits of one scope entry as text. An entry without limits, or one whose interface the
/// registry does not list, answers an empty list.
export async function limitTexts(rule: string, limits: readonly RawLimit[]): Promise<string[]> {
  if (limits.length === 0) return [];

  const definition = await interfaceOf(rule);
  if (definition === null) return describeLimits(limits, new Map());

  return describeLimits(limits, await inputsByHash(definition));
}
