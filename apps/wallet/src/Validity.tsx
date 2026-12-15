// The validity of a prepared text, shown the same way wherever the owner reviews a text and signs
// it: a quiet countdown, then a notice and a refresh when the window ends. The owner always reads
// the new text before signing, so a refresh never signs.

import { Button } from "@solana/ui/button";
import { useEffect, useState } from "react";

import { chainNowMs, refreshChainClock } from "@/devnet/chain-clock";
import { PREVIEW_EXPIRED_COPY } from "@/devnet/errors";
import { countdown, type Validity, validityAt } from "@/model/validity";

export const REFRESH_LABEL = "Refresh preview";

/// The validity of the text that ends at `expiresAt` (Unix seconds), read every second against
/// chain time. The chain clock is read again every 45 seconds. `null` stands for no text.
export function useValidity(
  expiresAt: number | null,
  state: { refreshing: boolean; lateSignature: boolean }
): Validity | null {
  const [nowMs, setNowMs] = useState(chainNowMs);

  useEffect(() => {
    if (expiresAt === null) return;

    setNowMs(chainNowMs());
    const timer = setInterval(() => {
      void refreshChainClock();
      setNowMs(chainNowMs());
    }, 1000);
    return () => clearInterval(timer);
  }, [expiresAt]);

  if (expiresAt === null) return null;

  return validityAt({ expiresAt, nowMs, ...state });
}

/// The countdown, or the notice that the preview expired.
export function ValidityNote(props: { validity: Validity }) {
  const { validity } = props;

  switch (validity.kind) {
    case "fresh":
      return (
        <span className="type-body-xs text-subtle">
          Valid for {countdown(validity.secondsLeft)}
        </span>
      );
    case "expiring":
      return (
        <span className="type-body-xs text-warning" role="timer">
          Expires in {countdown(validity.secondsLeft)}
        </span>
      );
    case "expired":
      return (
        <p className="type-body-xs text-danger" role="alert">
          {validity.late ? PREVIEW_EXPIRED_COPY.signed : PREVIEW_EXPIRED_COPY.unsigned}
        </p>
      );
    case "refreshing":
      return <span className="type-body-xs text-subtle">Getting a new preview…</span>;
    case "untimed":
      return null;
    default:
      return validity satisfies never;
  }
}

/// What the new preview changed against the one that expired. `null` before any refresh.
export function RefreshedChanges(props: { changes: string[] | null }) {
  if (props.changes === null) return null;

  if (props.changes.length === 0)
    return <p className="type-body-xs text-subtle">The new preview states the same values.</p>;

  return (
    <div className="flex flex-col gap-2xs" role="status">
      <span className="type-body-xs-strong text-strong">Changed in this preview</span>
      <ul className="flex flex-col gap-2xs">
        {props.changes.map((line) => (
          <li key={line} className="type-mono-sm wrap-anywhere text-strong">
            {line}
          </li>
        ))}
      </ul>
    </div>
  );
}

/// The button that takes the place of Sign when the preview expired.
export function RefreshButton(props: { onRefresh: () => void; size?: "sm" | "lg" }) {
  return (
    <Button size={props.size ?? "sm"} onClick={props.onRefresh}>
      {REFRESH_LABEL}
    </Button>
  );
}
