// Plans the steps that a typed `then` moved out of the box before their plan was back. One step
// plans at a time, because a step plans after the plan of the step before it.

import type { CommandContext } from "@intents/command/context";
import { fitPlacement } from "@intents/command/fill/fit";
import { pendingInputs } from "@intents/command/fill/pending-inputs";
import { type Parsed, parse } from "@intents/command/parse";
import { problemLines } from "@intents/command/problem-lines";
import { withQuotedFirstStep } from "@intents/command/then";
import { wordsOf } from "@intents/command/words";
import { type RefObject, useEffect, useState } from "react";

import type { WalletState } from "@/data";
import { type EarlierStep, earlierStep, planningStep } from "./earlier-steps";
import { type Flow, useFlow } from "./Flow";
import { planProblem } from "./plan-problem";
import { NO_READINGS, type Readings, useFlowReadings } from "./readings";

export type ContextOf = (
  steps: readonly EarlierStep[],
  readings: Readings
) => CommandContext<WalletState>;

type PlanningStep = Extract<EarlierStep, { kind: "planning" }>;

/// The first step that has no plan. Every step before it has one.
const unplannedAt = (steps: readonly EarlierStep[]): number =>
  steps.findIndex((step) => step.kind !== "planned");

function failure(step: PlanningStep, parsed: Parsed, context: CommandContext, flow: Flow) {
  const { preview } = flow;
  const refused = preview.kind === "problem" || preview.kind === "failed";
  const readsDone = preview.kind === "incomplete" && pendingInputs(parsed, context).length === 0;
  const problems = problemLines(parsed, context, planProblem(flow), null).map((line) => line.text);
  if (!(refused || (readsDone && problems.length > 0))) return null;

  return {
    kind: "failed",
    text: step.text,
    problems,
    cause: refused ? "plan" : "command",
  } as const;
}

/// A step whose command had a problem plans again when the problem is gone, as it is when the
/// holdings load after the person typed.
function recovered(step: EarlierStep, parsed: Parsed, context: CommandContext): EarlierStep | null {
  if (step.kind !== "failed" || step.cause !== "command") return null;

  return problemLines(parsed, context, { kind: "none" }, null).length === 0
    ? planningStep(step.text, parsed)
    : null;
}

/// What the step becomes now, or `null` while it waits for the plan or a read.
function settled(
  step: PlanningStep,
  parsed: Parsed,
  context: CommandContext,
  flow: Flow,
  placedFits: Set<string>
): EarlierStep | null {
  if (flow.preview.kind === "ready") return earlierStep(step.text, parsed, flow.preview);

  const whole = { command: step.text, next: { start: step.text.length, text: "" } };
  const quoted = withQuotedFirstStep(step.text, whole, parsed, context);
  if (quoted !== null) return { ...step, text: quoted.trim() };

  const { fit } = flow;
  if (fit !== null && !placedFits.has(fit.command)) {
    placedFits.add(fit.command);
    const placement = fitPlacement(parsed, fit.fit, context);
    if (placement !== null) return { ...step, text: placement.text.trim() };
  }

  return failure(step, parsed, context, flow);
}

/// `settle` replaces the step that `from` was, with what it became.
export function useStepPlanner(input: {
  steps: readonly EarlierStep[];
  contextOf: ContextOf;
  placedFits: RefObject<Set<string>>;
  settle: (position: number, from: EarlierStep, to: EarlierStep) => void;
}) {
  const [readings, setReadings] = useState<Readings>(NO_READINGS);
  const position = unplannedAt(input.steps);
  const step = input.steps[position];
  const before = input.steps.slice(0, Math.max(position, 0));
  const context = input.contextOf(before, readings);
  const parsed = parse(wordsOf(step === undefined ? "" : step.text), context);
  const flow = useFlow(parsed, context, before, () => undefined);

  useFlowReadings(flow, setReadings);

  useEffect(() => {
    if (step === undefined) return;

    const next =
      step.kind === "planning"
        ? settled(step, parsed, context, flow, input.placedFits.current)
        : recovered(step, parsed, context);
    if (next !== null) input.settle(position, step, next);
  });
}
