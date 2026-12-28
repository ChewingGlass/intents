// The steps of a planned text, as the preview shows them. The review returns one list of guarantees
// for the whole plan. The wallet plans a step after the steps before it, so each earlier plan states
// how many of those guarantees its steps have.

import type { Movement } from "./movements";

export interface PlanStep {
  /// The sentence of each postcondition of the step, in the order that verification checks them.
  guarantees: string[];
  /// What the acting address gives and gets in the step, by its interface's flow checks.
  movements: Movement[];
}

/// The guarantees of `plan` by step. The steps before the last one take as many sentences as they
/// had in `earlier`, the plan up to them. The last step takes the rest.
export function guaranteesByStep(
  plan: readonly string[],
  earlier: readonly Pick<PlanStep, "guarantees">[]
): string[][] {
  const split = earlier.reduce<{ steps: string[][]; start: number }>(
    (parts, step) => {
      const end = parts.start + step.guarantees.length;
      return { steps: [...parts.steps, plan.slice(parts.start, end)], start: end };
    },
    { steps: [], start: 0 }
  );

  return [...split.steps, plan.slice(split.start)];
}

/// How many guarantees the plan holds over all its steps.
export const guaranteeCount = (steps: readonly Pick<PlanStep, "guarantees">[]): number =>
  steps.reduce((count, step) => count + step.guarantees.length, 0);
