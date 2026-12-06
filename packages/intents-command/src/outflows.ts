// What an action's postconditions say leaves the acting address. An `outflow` names the mint and
// the most that leaves, each as an input of the action, so the box knows which mint the person must
// hold and which amount spends it, with no rule per action.

import { z } from "zod";

import type { Action } from "#/model/actions";

const Outflow = z.object({ outflow: z.object({ mint: z.string(), max: z.string() }) });

const outflowsOf = (action: Action) =>
  action.definition.postConditions.flatMap((condition) => {
    const parsed = Outflow.safeParse(condition);
    return parsed.success ? [parsed.data.outflow] : [];
  });

/// Whether an outflow bounds what leaves by input `key`, so the amount spends a holding.
export function spendsAmount(action: Action, key: string): boolean {
  return outflowsOf(action).some((outflow) => outflow.max === `{inputs.${key}}`);
}

/// Whether an outflow sends the mint that input `key` names, so the acting address must hold it.
export function sendsMint(action: Action, key: string): boolean {
  return outflowsOf(action).some((outflow) => outflow.mint === `{inputs.${key}}`);
}
