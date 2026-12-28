// What an intent moves for the address that acts, from its interface's `outflow` and `inflow`
// postconditions with the intent's inputs. The checks bound what moves, so the page shows these
// bounds and never an amount of its own. A mint that only an output names comes from the plan, which
// states the mint of each measured output. A reference that neither holds leaves its row without it.

import { type InterfaceDefinition, isReadAmount, type MeasuredMint } from "@intents/client/service";
import { z } from "zod";

/// An amount as the intent holds it: a decimal that the service converts with the mint's decimals,
/// or base units, such as a read's minimum.
export type Bound =
  | { kind: "decimal"; text: string }
  /// `decimals` are those that the interface states for the amount. A mint's own are null here.
  | { kind: "units"; units: bigint; decimals: number | null };

export interface Movement {
  direction: "gives" | "gets";
  /// The index of its postcondition in the interface, which is also its guarantee's index.
  condition: number;
  /// The mint's reference in the interface, such as `{outputs.shareMint}`, and its value, if an input
  /// holds it.
  mintReference: string;
  mint: string | null;
  /// The bound's reference in the interface, such as `{inputs.amount}`.
  amountReference: string;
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
const Decimals = z.coerce.number().int().nonnegative();

/// The decimals that another input states for the amount `name`, as a new coin's `decimals` does.
function statedDecimals(
  definition: Pick<InterfaceDefinition, "inputs">,
  inputs: Readonly<Record<string, unknown>>,
  name: string | undefined
): number | null {
  const unit = definition.inputs.find((input) => input.name === name)?.display?.amount;
  if (unit === undefined || !("decimals" in unit)) return null;

  const source = INPUT.exec(String(unit.decimals))?.[1];
  const stated =
    source === undefined
      ? unit.decimals
      : (inputs[source] ?? definition.inputs.find((input) => input.name === source)?.default);
  const decimals = Decimals.safeParse(stated);
  return decimals.success ? decimals.data : null;
}

function boundOf(value: unknown, decimals: number | null): Bound | null {
  const decimal = Decimal.safeParse(value);
  if (decimal.success) return { kind: "decimal", text: decimal.data.decimal };
  if (isReadAmount(value))
    return { kind: "units", units: BigInt(value.amount), decimals: value.decimals };

  const text = typeof value === "number" ? String(value) : value;
  return typeof text === "string" && UNITS.test(text)
    ? { kind: "units", units: BigInt(text), decimals }
    : null;
}

const asText = (value: unknown) => (typeof value === "string" ? value : null);

/// The outflows and inflows of `actor`, in the order that the interface states them.
export function movementsOf(
  definition: Pick<InterfaceDefinition, "postConditions" | "inputs">,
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
        amountReference: amount,
        bound: boundOf(
          resolved(amount, inputs),
          statedDecimals(definition, inputs, INPUT.exec(amount)?.[1])
        ),
      },
    ];
  });
}

/// An amount that a measured output reports, with its mint.
export interface MeasuredAmount {
  units: bigint;
  decimals: number;
  mint: string;
}

type MeasuredOutputs = Pick<InterfaceDefinition, "measuredOutputs">;

/// The names of the measured outputs whose amount the interface counts in the movement's mint.
const countedIn = (movement: Movement, definition: MeasuredOutputs): string[] =>
  (definition.measuredOutputs ?? []).flatMap((output) => {
    const amount = output.display?.amount;
    const counted =
      amount !== undefined && "mint" in amount && amount.mint === movement.mintReference;
    return counted ? [output.name] : [];
  });

/// The movements with each mint that only an output names taken from the plan's answer. The plan
/// states the mint of each measured output, and an output counted in the movement's mint has its mint.
export function withPlannedMints(
  movements: readonly Movement[],
  definition: MeasuredOutputs,
  measuredMints: readonly MeasuredMint[]
): Movement[] {
  return movements.map((movement) => {
    if (movement.mint !== null) return movement;

    const counted = countedIn(movement, definition);
    const planned = measuredMints.find(({ output }) => counted.includes(output));
    return planned === undefined ? movement : { ...movement, mint: planned.mint };
  });
}

/// The amount that the measured outputs report for an inflow: the output whose amount the interface
/// counts in the inflow's mint. Several such outputs give no answer, because none is the inflow.
export function measuredAmount(
  movement: Movement,
  definition: MeasuredOutputs,
  outputs: Readonly<Record<string, unknown>>
): MeasuredAmount | null {
  const [only, second] = countedIn(movement, definition);
  const value = only === undefined || second !== undefined ? undefined : outputs[only];
  if (!isReadAmount(value)) return null;

  return { units: BigInt(value.amount), decimals: value.decimals, mint: value.mint };
}
