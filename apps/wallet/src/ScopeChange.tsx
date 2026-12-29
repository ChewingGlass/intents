// The change of the scope that waits for the scope's delay: what it is, when it can run, and the
// texts that finish it or cancel it. Finishing signs the recorded intents again.

import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import type { ReactNode } from "react";
import type { ScopeView } from "@/devnet/scope";
import {
  type ChangeReadiness,
  changeWindow,
  readinessAt,
  usePendingChange,
  type WaitingChange,
  waitingChangeOf,
} from "@/devnet/scope-change";
import { useChainNowMs } from "@/devnet/use-chain-now";
import { Panel } from "@/Panel";

const timeOf = (seconds: number) => new Date(seconds * 1000).toLocaleString();

function readinessCopy(
  readiness: ChangeReadiness,
  { readyAt, expiresAt }: ReturnType<typeof changeWindow>
): string {
  switch (readiness) {
    case "waiting":
      return `You can finish it from ${timeOf(readyAt)} until ${timeOf(expiresAt)}.`;
    case "ready":
      return `You can finish it now, until ${timeOf(expiresAt)}.`;
    case "expired":
      return `It expired at ${timeOf(expiresAt)}. Make the change again to start a new delay.`;
    default:
      return readiness satisfies never;
  }
}

/// `review` renders the review of the finished change in place of the buttons.
export function PendingScopeChange(props: {
  scope: ScopeView;
  disabled: boolean;
  onFinish: (change: WaitingChange) => void;
  onCancel: () => void;
  review: ReactNode;
}) {
  const { scope } = props;
  const change = usePendingChange(scope);
  const chainNowMs = useChainNowMs(change !== undefined && change !== null);
  if (change === undefined || change === null) return null;

  const window = changeWindow(change, scope.loosenDelayHours);
  const readiness = readinessAt(window, (chainNowMs ?? Date.now()) / 1000);
  const waiting = waitingChangeOf(scope.address, change);

  return (
    <Panel size="sm" className="min-w-0" render={<section aria-label="Waiting change" />}>
      <Card.Title>A change is waiting</Card.Title>
      <Card.Description className="wrap-anywhere">
        {waiting === null
          ? "This browser did not record what the change is. To finish it, make the same change again while it can still run."
          : waiting.display}
      </Card.Description>
      <Card.Description>
        {readinessCopy(readiness, window)} Starting another delayed change replaces this one.
      </Card.Description>
      {props.review ?? (
        <div className="flex gap-2xs">
          {waiting !== null && readiness === "ready" && (
            <Button size="sm" disabled={props.disabled} onClick={() => props.onFinish(waiting)}>
              Finish the change
            </Button>
          )}
          <Button size="sm" variant="secondary" disabled={props.disabled} onClick={props.onCancel}>
            Cancel the change
          </Button>
        </div>
      )}
    </Panel>
  );
}
