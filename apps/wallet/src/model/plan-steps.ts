// The steps of a planned text, as the preview shows them.

import type { Movement } from "./movements";

export interface PlanStep {
  /// The sentence of each postcondition of the step, in the order that verification checks them.
  /// The review of the text gives them.
  guarantees: string[];
  /// What the acting address gives and gets in the step, by its interface's flow checks.
  movements: Movement[];
}

/// How many guarantees the plan holds over all its steps.
export const guaranteeCount = (steps: readonly Pick<PlanStep, "guarantees">[]): number =>
  steps.reduce((count, step) => count + step.guarantees.length, 0);
