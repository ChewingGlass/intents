// The parts that every Try it console shares: the card of one call, its run button, the head of its
// outcome, and a refusal.

import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import type { ReactNode } from "react";
import { CODE_BOX } from "@/components/Code";
import { Details } from "@/components/Details";
import { Notice } from "@/components/Notice";
import { Panel } from "@/components/Panel";
import { fieldProblem } from "@/errors";
import { programError } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";
import type { CallError, Outcome } from "@/run";

export function Card(props: { number: number; title: string; host: string; children: ReactNode }) {
  return (
    <Panel className="min-w-0">
      <header className="flex flex-wrap items-center gap-xs">
        <span className="grid size-control-xs shrink-0 place-items-center rounded-full bg-emphasized type-body-xs-strong text-strong">
          {props.number}
        </span>
        <span className="min-w-0 type-mono-sm text-strong wrap-anywhere">{props.title}</span>
        <span className="ms-auto type-body-xs text-subtle">{props.host}</span>
      </header>
      {props.children}
    </Panel>
  );
}

export function RunButton(props: { label: string; disabled: boolean; onClick: () => void }) {
  return (
    <div>
      <Button disabled={props.disabled} onClick={props.onClick}>
        {props.label}
      </Button>
    </div>
  );
}

export function OutcomeHead<T>({ outcome, okLabel }: { outcome: Outcome<T>; okLabel: string }) {
  return (
    <div className="flex flex-wrap items-center gap-xs">
      <Badge tone={outcome.ok ? "success" : "danger"}>
        {outcome.ok ? okLabel : (outcome.error.status ?? "refused")}
      </Badge>
      {!outcome.ok && <span className="type-mono-xs text-subtle">{outcome.error.code}</span>}
      <span className="ms-auto type-body-xs text-subtle">{outcome.ms} ms</span>
    </div>
  );
}

/// A refusal that names a program's error leads with it. The whole error follows, folded. A retry
/// sends the same call again.
export function ErrorView({
  error,
  onRetry,
}: {
  error: CallError;
  onRetry?: (() => void) | undefined;
}) {
  const entries = useListEntries();
  const whole = [error.message, ...error.logs].join("\n");
  const refused = programError(whole, (address) => nameOf(address, [], entries));
  const [headline = ""] = error.message.split("\n");

  return (
    <Notice
      tone="danger"
      title={error.status === null ? "The call failed:" : "The service refused this request:"}
      action={
        onRetry === undefined ? undefined : (
          <div>
            <Button size="sm" variant="secondary" onClick={onRetry}>
              Try again
            </Button>
          </div>
        )
      }
    >
      <p>{fieldProblem(error) ?? (refused === null ? headline : `${refused}. Nothing landed.`)}</p>
      {(refused !== null || whole.includes("\n")) && (
        <Details summary="Full error">
          <pre className={`${CODE_BOX} whitespace-pre-wrap`}>{whole}</pre>
        </Details>
      )}
    </Notice>
  );
}
