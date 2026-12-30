// The command of an action that a refusal names for the person to run first, such as a stake
// pool's epoch update before a deposit into the pool. The service names the action by its interface
// and its inputs. The command writes each input as the bar would, so a labeled address shows its
// label.

import { choicesFor } from "#/choices";
import { type CommandContext, topActing } from "#/context";
import { valuesPlacement } from "#/jump";
import { actionsIn, slotsOf } from "#/model/actions";
import type { Placement } from "#/parse";

/// The action that the service's `runFirst` names: its interface with a version range, its inputs
/// as base58 addresses or decimal numbers, and how many times to run it.
export interface RunFirst {
  interface: string;
  inputs: Record<string, string>;
  times: number;
}

/// The command with the caret at its end, or `null` when the scope offers no such action.
export function runFirstPlacement(runFirst: RunFirst, context: CommandContext): Placement | null {
  const id = runFirst.interface.split("@")[0];
  const action = actionsIn(context.offered, context.scope.kind).find(
    (offered) => offered.id === id
  );
  if (action === undefined) return null;

  const slot = { context, action, values: {}, acting: topActing(context) };
  const filled = slotsOf(action).flatMap((step) => {
    const value = runFirst.inputs[step.key];
    if (value === undefined) return [];

    const choice = choicesFor(step, slot).find((candidate) => candidate.value === value);
    return [[step.key, choice?.key ?? value] as const];
  });
  const last = filled.at(-1)?.[0];

  return last === undefined
    ? null
    : valuesPlacement(action, Object.fromEntries(filled), last, context);
}
