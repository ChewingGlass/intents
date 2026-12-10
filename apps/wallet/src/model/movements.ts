// What an intent moves for the address that acts, from its interface's `outflow` and `inflow`
// postconditions with the intent's inputs. The checks bound what moves, so the page shows these
// bounds and never an amount of its own. A reference that no input holds, such as an output's mint,
// leaves its row without that value.

import { type InterfaceDefinition, isReadAmount } from "@sdp/intents-client/service";
import { z } from "zod";

/// An amount as the intent holds it: a decimal that the service converts with the mint's decimals,
/// or base units, such as a read's minimum.
export type Bound = { kind: "decimal"; text: string } | { kind: "units"; units: bigint };

export interface Movement {
  direction: "gives" | "gets";
  /// The index of its postcondition in the interface, which is also its guarantee's index.
  condition: number;
  /// The mint's reference in the interface, such as `{outputs.shareMint}`, and its value, if an input
  /// holds it.
  mintReference: string;
  mint: string | null;
  bound: Bound | null;
}

const Reference = z.union([z.string(), z.number()]).transform(String);
const Outflow = z.object({
  outflow: z.object({ from: Reference, mint: Reference, max: Reference }),
});
const Inflow = z.object({ inflow: z.object({ to: Reference, mint: Reference, min: Reference }) });

const INPUT = /^\{inputs\.(\w+)\}$/;
const ANY_REFERENCE = /^\{\w+\.\w+\}$/;

/// The value that a reference names: an input's value, a literal, or null for an output.
function resolved(reference: string, inputs: Readonly<Record<string, unknown>>): unknown {
  const input = INPUT.exec(reference)?.[1];
  if (input !== undefined) return inputs[input] ?? null;

  return ANY_REFERENCE.test(reference) ? null : reference;
}

const Decimal = z.object({ decimal: z.string() });
const UNITS = /^\d+$/;

function boundOf(value: unknown): Bound | null {
  const decimal = Decimal.safeParse(value);
  if (decimal.success) return { kind: "decimal", text: decimal.data.decimal };
  if (isReadAmount(value)) return { kind: "units", units: BigInt(value.amount) };

  const text = typeof value === "number" ? String(value) : value;
  return typeof text === "string" && UNITS.test(text)
    ? { kind: "units", units: BigInt(text) }
    : null;
}

const asText = (value: unknown) => (typeof value === "string" ? value : null);

/// The outflows and inflows of `actor`, in the order that the interface states them.
export function movementsOf(
  definition: Pick<InterfaceDefinition, "postConditions">,
  inputs: Readonly<Record<string, unknown>>,
  actor: string
): Movement[] {
  return definition.postConditions.flatMap((condition, index): Movement[] => {
    const outflow = Outflow.safeParse(condition);
    const inflow = Inflow.safeParse(condition);
    // An outflow bounded at "0" moves nothing.
    if (outflow.success && outflow.data.outflow.max === "0") return [];

    const check = outflow.success
      ? { direction: "gives" as const, party: outflow.data.outflow.from, ...outflow.data.outflow }
      : inflow.success
        ? { direction: "gets" as const, party: inflow.data.inflow.to, ...inflow.data.inflow }
        : null;
    if (check === null || resolved(check.party, inputs) !== actor) return [];

    const amount = "max" in check ? check.max : check.min;
    return [
      {
        direction: check.direction,
        condition: index,
        mintReference: check.mint,
        mint: asText(resolved(check.mint, inputs)),
        bound: boundOf(resolved(amount, inputs)),
      },
    ];
  });
}

/// An amount that a landed output reports, with its mint.
export interface LandedAmount {
  units: bigint;
  decimals: number;
  mint: string;
}

/// The amount that the landed outputs report for an inflow: the output whose amount the interface
/// counts in the inflow's mint. Several such outputs give no answer, because none is the inflow.
export function landedAmount(
  movement: Movement,
  definition: Pick<InterfaceDefinition, "landedOutputs">,
  outputs: Readonly<Record<string, unknown>>
): LandedAmount | null {
  const counted = (definition.landedOutputs ?? []).filter((output) => {
    const amount = output.display?.amount;
    return amount !== undefined && "mint" in amount && amount.mint === movement.mintReference;
  });
  const [only, second] = counted;
  const value = only === undefined || second !== undefined ? undefined : outputs[only.name];
  if (!isReadAmount(value)) return null;

  return { units: BigInt(value.amount), decimals: value.decimals, mint: value.mint };
}
