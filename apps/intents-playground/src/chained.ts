// The plan before the form's intent, and the amounts that the form reads from it (`DESIGN.md`, 4.1).

import type { InterfaceDefinition, OutputReference } from "@intents/client/service";
import { type ChainSource, chainSources, type PlanMember } from "@intents/command/chain";
import { useState } from "react";
import type { FormValues } from "@/intent";

/// An intent that the person added to the plan. The plan runs it before the form's intent.
export interface EarlierIntent extends PlanMember {
  definition: InterfaceDefinition;
  /// The intent as the plan request holds it.
  intent: object;
}

/// What each amount of the form can read, and what it reads.
export interface Chaining {
  sources: Readonly<Record<string, ChainSource[]>>;
  picked: Readonly<Record<string, ChainSource>>;
  /// `null` returns the input to a typed amount.
  pick: (input: string, from: OutputReference | null) => void;
}

const isFrom = (from: OutputReference) => (source: ChainSource) =>
  source.from.intent === from.intent && source.from.output === from.output;

/// A pick holds only while the plan still offers its output, so a changed mint or a removed intent
/// returns the input to its typed amount.
export function useChaining(
  definition: InterfaceDefinition | null,
  values: FormValues,
  earlier: readonly EarlierIntent[]
): Chaining {
  const [picks, setPicks] = useState<Record<string, Record<string, OutputReference>>>({});
  const id = definition?.id ?? "";
  const own = picks[id] ?? {};
  const reads = Object.fromEntries(Object.entries(own).map(([input, from]) => [input, { from }]));

  const sources =
    definition === null
      ? {}
      : Object.fromEntries(
          definition.inputs.map(({ name }) => [
            name,
            chainSources(earlier, { definition, inputs: { ...values, ...reads } }, name),
          ])
        );
  const picked = Object.fromEntries(
    Object.entries(own).flatMap(([input, from]) => {
      const source = sources[input]?.find(isFrom(from));
      return source === undefined ? [] : [[input, source]];
    })
  );

  const pick = (input: string, from: OutputReference | null) =>
    setPicks((previous) => {
      const { [input]: _replaced, ...others } = previous[id] ?? {};

      return { ...previous, [id]: from === null ? others : { ...others, [input]: from } };
    });

  return { sources, picked, pick };
}
