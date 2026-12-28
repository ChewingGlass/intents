import { Spinner } from "@solana/ui/spinner";
import type { ReactNode } from "react";

/// A line that says what the page waits for, with a spinner.
export function Pending(props: { children: ReactNode }) {
  return (
    <p role="status" className="flex items-center gap-xs type-body-sm text-subtle">
      <Spinner aria-hidden />
      {props.children}
    </p>
  );
}

/// A quiet line that stands in for content that is not there.
export function Quiet(props: { children: ReactNode }) {
  return <p className="type-body-sm text-subtle">{props.children}</p>;
}
