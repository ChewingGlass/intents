// Every failure that the wallet shows, with the Explorer links of the transaction that failed, so a
// person can simulate it again in the inspector.

import { Link } from "@solana/ui/link";

import type { ExplorerLink } from "@/devnet/config";
import { explorerLinks } from "@/devnet/config";
import { describeUnknown, failedTransaction } from "@/devnet/errors";

export function ExplorerLinks(props: { links: readonly ExplorerLink[] }) {
  if (props.links.length === 0) return null;

  return (
    <span className="flex flex-wrap gap-x-md gap-y-2xs type-body-xs">
      {props.links.map((link) => (
        <Link key={link.href} href={link.href} target="_blank" rel="noreferrer">
          {link.label}
        </Link>
      ))}
    </span>
  );
}

/// `lead` starts the text, such as what could not be done.
export function TransactionFailure(props: { error: unknown; lead?: string }) {
  return (
    <div className="flex flex-col gap-2xs">
      <p className="type-body-xs whitespace-pre-line text-danger">
        {props.lead}
        {describeUnknown(props.error)}
      </p>
      <ExplorerLinks links={explorerLinks(failedTransaction(props.error))} />
    </div>
  );
}
