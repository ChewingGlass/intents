import type { InterfaceDefinition } from "@intents/client/service";
import { z } from "zod";

const Type = z.union([z.string(), z.object({ array: z.string() })]);
const Value = z.union([z.string(), z.number(), z.boolean(), z.array(z.string())]);
const Amount = z.union([z.object({ mint: z.string() }), z.object({ decimals: z.string() })]);
const Display = z.object({ amount: Amount.exactOptional() });

const Input = z.object({
  name: z.string(),
  type: Type,
  signer: z.boolean().exactOptional(),
  optional: z.boolean().exactOptional(),
  display: Display.exactOptional(),
  labelKind: z.string().exactOptional(),
  from: z.string().exactOptional(),
  default: Value.exactOptional(),
  new: z.literal(true).exactOptional(),
  rank: z.enum(["higher", "lower"]).exactOptional(),
});

const Output = z.object({
  name: z.string(),
  type: Type,
  display: Display.exactOptional(),
  labelKind: z.string().exactOptional(),
  from: z.string().exactOptional(),
  rentPayer: z.string().exactOptional(),
});

const Interface = z.object({
  id: z.string(),
  version: z.string(),
  read: z.literal(true).exactOptional(),
  suggestions: z.string().exactOptional(),
  reads: z
    .array(
      z.object({ name: z.string(), interface: z.string(), inputs: z.record(z.string(), Value) })
    )
    .exactOptional(),
  inputs: z.array(Input),
  outputs: z.array(Output),
  display: z.string(),
  keywords: z.array(z.string()).exactOptional(),
  postConditions: z.array(z.looseObject({ message: z.string().exactOptional() })),
  measuredOutputs: z.array(Output).exactOptional(),
});

export function interfaceDocument(value: unknown): InterfaceDefinition {
  return Interface.parse(value);
}
