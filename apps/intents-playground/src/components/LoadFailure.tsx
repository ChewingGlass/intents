import { Button } from "@solana/ui/button";
import { Notice } from "@/components/Notice";
import { describe } from "@/errors";

/// A read that failed: what did not load, the reason, and a button that reads again.
export function LoadFailure(props: { what: string; error: unknown; onRetry: () => unknown }) {
  return (
    <Notice
      tone="danger"
      title={props.what}
      action={
        <div>
          <Button size="sm" variant="secondary" onClick={() => props.onRetry()}>
            Try again
          </Button>
        </div>
      }
    >
      <p className="whitespace-pre-line">{describe(props.error)}</p>
    </Notice>
  );
}
