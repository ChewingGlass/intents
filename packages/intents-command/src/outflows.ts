// What an action's postconditions say leaves the acting address. An `outflow` names the mint and
// the most that leaves, each as an input of the action, so the box knows which mint the person must
// hold and which amount spends it, with no rule per action.

import type { InterfaceDefinition } from "@intents/client/service";
import { z } from "zod";

import type { Action } from "#/model/actions";

const Outflow = z.object({
  outflow: z.object({ from: z.string().optional(), mint: z.string(), max: z.string() }),
});
const Inflow = z.object({
  inflow: z.object({ to: z.string(), mint: z.string().optional(), min: z.string().optional() }),
});

type Conditioned = { definition: Pick<InterfaceDefinition, "postConditions"> };

/// An outflow bounded at `"0"` sends nothing, so it is not one of them.
const outflowsOf = (action: Conditioned) =>
  action.definition.postConditions.flatMap((condition) => {
    const parsed = Outflow.safeParse(condition);
    return parsed.success && parsed.data.outflow.max !== "0" ? [parsed.data.outflow] : [];
  });

/// Whether an outflow bounds what leaves by input `key`, so the amount spends a holding.
export function spendsAmount(action: Conditioned, key: string): boolean {
  return outflowsOf(action).some((outflow) => outflow.max === `{inputs.${key}}`);
}

/// Whether an outflow sends the mint that input `key` names, so the acting address must hold it.
export function sendsMint(action: Action, key: string): boolean {
  return outflowsOf(action).some((outflow) => outflow.mint === `{inputs.${key}}`);
}

/// Whether an outflow leaves a signer input, so the acting address sends.
export function sendsFromSigner(action: Action): boolean {
  const signers = action.definition.inputs.filter((input) => input.signer === true);
  return outflowsOf(action).some((outflow) =>
    signers.some((signer) => outflow.from === `{inputs.${signer.name}}`)
  );
}

/// The least that an inflow of `action` adds of the mint that `mint` references, as the interface
/// writes it, such as `{inputs.minOut}`.
export function leastAdded(action: Conditioned, mint: string): string | undefined {
  return action.definition.postConditions
    .map((condition) => Inflow.safeParse(condition).data?.inflow)
    .find((inflow) => inflow?.mint === mint)?.min;
}

/// The inputs that an inflow of `conditions` lands at, such as a send's recipient.
export function inflowInputs(conditions: readonly unknown[]): string[] {
  return conditions.flatMap((condition) => {
    const to = Inflow.safeParse(condition).data?.inflow.to ?? "";
    const name = /^\{inputs\.(\w+)\}$/.exec(to)?.[1];
    return name === undefined ? [] : [name];
  });
}

/// Whether input `key` names where the acting address sends to: an inflow lands there, and an
/// outflow leaves the signer. A mint's issue lands at its recipient and sends nothing.
export function receivesAt(action: Action, key: string): boolean {
  return sendsFromSigner(action) && inflowInputs(action.definition.postConditions).includes(key);
}
