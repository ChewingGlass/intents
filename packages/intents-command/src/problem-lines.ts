// The problem lines under the box: each problem that `checked` finds, named by its slot, then the
// problem of the service's plan. The slot at the caret shows its problem only once it is left.

import { words } from "#/model/inputs";
import type { CommandContext } from "./context";
import type { Parsed } from "./parse";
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
    const label = key === EXTRA ? "command" : named;
    return { key, label, message, text: `${label}: ${message}` };
  };
  const typed = Object.entries(checked(parsed, context).problems)
    .filter(([key]) => key !== typing)
    .map(([key, message]) => line(key, message));
  const service =
    plan.kind === "problem"
      ? [line(plan.key, plan.message)]
      : plan.kind === "failed"
        ? [{ key: null, label: "", message: plan.message, text: plan.message }]
        : [];

  const lines = [...typed, ...service];
  return lines.filter((one, at) => lines.findIndex((other) => other.text === one.text) === at);
}
