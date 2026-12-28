// The guarantees that the chain enforces, folded under one line. The give and get rows already state
// the amount bounds, so a person opens the list only to read the rest.

import { Button } from "@solana/ui/button";
import { useState } from "react";
import type { PlanStep } from "@/model/plan-steps";

/// The sentences that a step shows, each once.
function sentencesOf(step: PlanStep | undefined): string[] {
  return [...new Set(step?.guarantees ?? [])];
}

/// The number of sentences that the open list shows.
export function shownGuaranteeCount(steps: readonly PlanStep[]): number {
  return steps.reduce((total, step) => total + sentencesOf(step).length, 0);
}

function Sentences(props: { sentences: readonly string[]; named: (text: string) => string }) {
  return (
    <ul className="flex list-disc flex-col gap-xs ps-md type-body-sm text-strong">
      {props.sentences.map((sentence) => (
        <li key={sentence} className="wrap-anywhere">
          {props.named(sentence)}
        </li>
      ))}
    </ul>
  );
}

/// The registry's guarantees, rendered from the reviewed intent. Each step checks its own when it
/// runs, so a plan of several steps lists them under their step.
export function Enforced(props: {
  steps: readonly PlanStep[];
  commands: readonly string[];
  named: (text: string) => string;
}) {
  const [open, setOpen] = useState(false);
  const count = shownGuaranteeCount(props.steps);
  if (count === 0) return null;

  const grouped = props.steps.length > 1;

  return (
    <div className="flex min-w-0 flex-col gap-sm">
      <div className="flex flex-wrap items-center gap-x-xs">
        <span className="type-body-sm text-subtle">
          {count} {count === 1 ? "guarantee" : "guarantees"} enforced onchain
        </span>
        <Button
          variant="ghost"
          size="sm"
          aria-expanded={open}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => setOpen(!open)}
        >
          {open ? "Hide" : "Show"}
        </Button>
      </div>

      {open && !grouped && (
        <Sentences sentences={sentencesOf(props.steps[0])} named={props.named} />
      )}

      {open &&
        grouped &&
        props.steps.map((step, position) => {
          const title = [`Step ${position + 1}`, props.commands[position] ?? []].flat().join(" · ");

          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: a step's position in the plan is its identity.
            <section key={position} aria-label={title} className="flex min-w-0 flex-col gap-xs">
              <span className="type-body-xs text-subtle wrap-anywhere">{title}</span>
              <Sentences sentences={sentencesOf(step)} named={props.named} />
            </section>
          );
        })}
    </div>
  );
}
