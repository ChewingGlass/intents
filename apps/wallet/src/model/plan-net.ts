// What the vault gives and gets over a whole plan (`DESIGN.md`, 4.1). An input that reads an increase
// of an earlier step takes all that the step adds, so that inflow and the outflow that spends it stay
// inside the plan. An input that reads a field hands nothing over. Every other movement of every step
// is a bound that its own step checks. The bounds are never exact, so the wallet adds none of them
// across steps.

import type { ChainedInput } from "@intents/client/service";
import { referencedInput } from "@intents/command/model/inputs";

import type { Movement } from "./movements";
import type { PlanStep } from "./plan-steps";

export interface PlanMovement {
  /// The position of the step in the plan, from zero.
  step: number;
  movement: Movement;
}

/// Whether `input`, which step `reader` reads, takes the movement of `step` whole.
function handsOver(input: ChainedInput, reader: number, step: number, movement: Movement): boolean {
  if (input.measurement === "field") return false;

  switch (movement.direction) {
    case "gets":
      return input.from.intent === step && movement.mint === input.estimate.mint;
    case "gives":
      return reader === step && referencedInput(movement.amountReference) === input.input;
  }
}

/// The movements of the plan that leave or reach the vault, in the order of the steps.
export function netMovements(
  steps: readonly PlanStep[],
  chained: readonly (readonly ChainedInput[])[]
): PlanMovement[] {
  const inside = (step: number, movement: Movement) =>
    chained.some((inputs, reader) =>
      inputs.some((input) => handsOver(input, reader, step, movement))
    );

  return steps.flatMap(({ movements }, step) =>
    movements.filter((movement) => !inside(step, movement)).map((movement) => ({ step, movement }))
  );
}
