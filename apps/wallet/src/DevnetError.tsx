import { Button } from "@solana/ui/button";

import { TOUCH_BUTTON } from "@/touch";

/// A read that devnet did not answer, with the control that reads it again.
export function DevnetError(props: { reason: string; retrying: boolean; onRetry: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-xs">
      <p className="type-body-xs text-danger">Devnet did not answer: {props.reason}</p>
      <Button
        size="xs"
        variant="secondary"
        className={TOUCH_BUTTON}
        disabled={props.retrying}
        onClick={props.onRetry}
      >
        {props.retrying ? "Trying again…" : "Try again"}
      </Button>
    </div>
  );
}
