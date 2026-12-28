// The amounts that a later intent of a plan can read from an earlier one (`DESIGN.md`, 4.1). The
// definitions decide it: an earlier output that an inflow bounds from below, for an amount that an
// outflow of the later intent bounds from above.

import type { InterfaceDefinition, MeasuredMint, OutputReference } from "@intents/client/service";
import { z } from "zod";

import { referencedInput } from "#/model/inputs";
import { leastAdded, spendsAmount } from "#/outflows";

/// An intent of a plan, with its inputs as the request or the form states them.
export interface PlanMember {
  definition: Pick<InterfaceDefinition, "inputs" | "postConditions" | "measuredOutputs">;
  inputs: Readonly<Record<string, unknown>>;
  /// What the member's own plan answered, once it has one.
  measuredMints?: readonly MeasuredMint[];
  /// Set while the member's own plan is not back, so its inputs are not known yet.
  planning?: true;
}

export interface ChainSource {
  from: OutputReference;
  /// `null` when only the earlier intent's implementation knows the mint, and no plan answered it.
  mint: string | null;
  /// The least that the earlier intent adds, as its inputs state it. It stands for the amount in a
  /// read that needs a number, such as the later intent's quote.
  minimum: unknown;
  /// Whether the earlier intent is still planning, so `mint` and `minimum` are not known yet.
  planning: boolean;
}

const Reading = z.object({ from: z.object({ intent: z.number(), output: z.string() }) });

const sameOutput = (a: OutputReference, b: OutputReference) =>
  a.intent === b.intent && a.output === b.output;

/// The outputs that `inputs` already read. A plan reads each output once.
function outputsRead(inputs: Readonly<Record<string, unknown>>): OutputReference[] {
  return Object.values(inputs).flatMap((value) => {
    const reading = Reading.safeParse(value);
    return reading.success ? [reading.data.from] : [];
  });
}

/// The mint that `reference` names, or `null` while no input states it.
function mintOf(reference: string, inputs: Readonly<Record<string, unknown>>): string | null {
  if (!reference.startsWith("{")) return reference;

  const input = referencedInput(reference);
  const stated = input === null ? null : inputs[input];
  return typeof stated === "string" && stated !== "" ? stated : null;
}

/// The amounts that a member of a plan adds and a later one can read.
export function sourcesOf(
  { definition, inputs, measuredMints, planning }: PlanMember,
  intent: number
): ChainSource[] {
  const planned = new Map(measuredMints?.map(({ output, mint }) => [output, mint]));

  return (definition.measuredOutputs ?? []).flatMap((output) => {
    const amount = output.display?.amount;
    if (amount === undefined || !("mint" in amount)) return [];

    const least = leastAdded({ definition }, amount.mint);
    const minimum = least === undefined ? null : referencedInput(least);
    return minimum === null
      ? []
      : [
          {
            from: { intent, output: output.name },
            mint: mintOf(amount.mint, inputs) ?? planned.get(output.name) ?? null,
            minimum: inputs[minimum],
            planning: planning === true,
          },
        ];
  });
}

/// What amount `input` of `later` can read from `earlier`, the intents before it in the plan. The
/// service has the last word: it also compares the owners and a mint that no input states.
export function chainSources(
  earlier: readonly PlanMember[],
  later: PlanMember,
  input: string
): ChainSource[] {
  const amount = later.definition.inputs.find(({ name }) => name === input)?.display?.amount;
  if (amount === undefined || !("mint" in amount) || !spendsAmount(later, input)) return [];

  const mint = mintOf(amount.mint, later.inputs);
  const { [input]: _own, ...others } = later.inputs;
  const taken = [...earlier.map((member) => member.inputs), others].flatMap(outputsRead);

  return earlier
    .flatMap(sourcesOf)
    .filter((source) => mint === null || source.mint === null || source.mint === mint)
    .filter((source) => !taken.some((read) => sameOutput(read, source.from)));
}
