// A phrase as the box writes it: filler words as they are, and slots as placeholders.

import type { Step } from "@/model/grammar";

/// A slot's placeholder in the ghost text, such as `<to>`.
export const placeholder = (label: string) => `<${label.toLowerCase()}>`;

/// The filler words that run from `from` up to the next slot, as the box writes them.
export function fillersFrom(steps: Step[], from: number): string[] {
  const end = steps.findIndex((step, index) => index >= from && step.kind === "slot");
  return steps
    .slice(from, end === -1 ? steps.length : end)
    .flatMap((step) => (step.kind === "word" ? step.words.slice(0, 1) : []));
}

export const templateOf = (steps: Step[]) =>
  steps.map((step) => (step.kind === "word" ? (step.words[0] ?? "") : placeholder(step.label)));
