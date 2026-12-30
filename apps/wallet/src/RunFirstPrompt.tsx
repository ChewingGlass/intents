// The action that a refusal names for the person to run first, such as a stake pool's epoch update
// before a deposit into the pool. A button writes its command in the bar. Nothing signs until the
// person signs that command, and the refused command waits for after it lands.

import type { CommandContext } from "@intents/command/context";
import type { Placement } from "@intents/command/parse";
import { type RunFirst, runFirstPlacement } from "@intents/command/run-first";
import { Button } from "@solana/ui/button";

import type { WalletState } from "@/data";

export function RunFirstPrompt(props: {
  runFirst: RunFirst;
  context: CommandContext<WalletState>;
  onRun: (placement: Placement) => void;
}) {
  const placement = runFirstPlacement(props.runFirst, props.context);
  const { times } = props.runFirst;
  const run = times > 1 ? `Run ${times} times, once for each part:` : "Run:";
  if (placement === null)
    return (
      <p role="status" className="type-body-xs text-subtle wrap-anywhere">
        Run {props.runFirst.interface.split("@")[0]} first. Your bunker does not offer it here.
      </p>
    );

  return (
    <div
      role="status"
      aria-label="Run first"
      className="flex flex-wrap items-center gap-xs type-body-xs text-subtle"
    >
      <span>{run}</span>
      <Button size="xs" variant="secondary" onClick={() => props.onRun(placement)}>
        {placement.text.trim()}
      </Button>
    </div>
  );
}

/// After the action that ran first lands, the command that it let through, one tap away.
export function ResumePrompt(props: { command: string; onResume: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-xs type-body-xs text-subtle">
      <span>Now:</span>
      <Button size="xs" variant="secondary" onClick={props.onResume}>
        {props.command}
      </Button>
    </div>
  );
}
