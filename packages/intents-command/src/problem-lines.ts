// The problem lines under the box: each problem that `checked` finds, named by its slot, then the
// problem of the service's plan. The slot at the caret shows its problem only once it is left.

import type { SlotStep } from "#/model/grammar";
import { words } from "#/model/inputs";
import type { CommandContext } from "./context";
import type { Parsed } from "./parse";
import { ACTING } from "./probes";
import { checked, EXTRA } from "./problems";

/// What the plan says about the command: a problem of one slot, a failure of the whole command, or
/// nothing to show.
export type PlanProblem =
  | { kind: "problem"; key: string; message: string }
  | { kind: "failed"; message: string }
  | { kind: "none" };

export interface ProblemLine {
  /// The slot's key, or null for a failure of the whole command.
  key: string | null;
  label: string;
  message: string;
  text: string;
}

/// The label of each slot by its key: a template slot's label, or an option's words, whether or not
/// the command sets it. A nested slot's key is `<intent key>/<key>`.
function slotLabels(parsed: Parsed, prefix: string): [string, string][] {
  const { action } = parsed;
  if (action === null) return [];

  const steps = action.phrase.steps.flatMap((step): [string, string][] => {
    if (step.kind !== "slot") return [];

    const own: [string, string] = [`${prefix}${step.key}`, step.label.toLowerCase()];
    if (step.type.kind !== "intent" || parsed.nested === null) return [own];

    return [own, ...slotLabels(parsed.nested.parsed, `${prefix}${step.key}/`)];
  });
  const options = action.phrase.options.map((option): [string, string] => [
    `${prefix}${option.slot.key}`,
    option.words.join(" "),
  ]);

  return [...steps, ...options];
}

/// The empty template slots that a later filled slot shows the person went past, as in "send sol to
/// bob" without an amount.
function skippedSlots(parsed: Parsed, missing: readonly string[]): SlotStep[] {
  const slots = (parsed.action?.phrase.steps ?? []).flatMap((step) =>
    step.kind === "slot" ? [step] : []
  );
  const lastFilled = slots.map((step) => (parsed.values[step.key] ?? "") !== "").lastIndexOf(true);
  return slots.filter((step, at) => at < lastFilled && missing.includes(step.key));
}

export function problemLines(
  parsed: Parsed,
  context: CommandContext,
  plan: PlanProblem,
  typing: string | null
): ProblemLine[] {
  const labels = new Map(slotLabels(parsed, ""));
  const line = (key: string, message: string): ProblemLine => {
    const read = /^read:(\w+)$/.exec(key)?.[1];
    const named = labels.get(key) ?? (read === undefined ? key : `${words(read)} read`);
    const label = key === EXTRA || key === ACTING ? "command" : named;
    return { key, label, message, text: `${label}: ${message}` };
  };
  const found = checked(parsed, context);
  const typed = Object.entries(found.problems)
    .filter(([key]) => key !== typing)
    .map(([key, message]) => line(key, message));
  const skipped = skippedSlots(parsed, found.missing).map((step) =>
    line(step.key, `enter ${step.hint}`)
  );
  const service =
    plan.kind === "problem"
      ? [line(plan.key, plan.message)]
      : plan.kind === "failed"
        ? [{ key: null, label: "", message: plan.message, text: plan.message }]
        : [];

  const lines = [...typed, ...skipped, ...service];
  return lines.filter((one, at) => lines.findIndex((other) => other.text === one.text) === at);
}
