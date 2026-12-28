// Copies the contacts of the key's other bunkers into the bunker in use. Each copy starts one
// naming command in a command bar, which the person reads and signs as any other.

import { namingAction } from "@intents/command/row-actions";
import { Button } from "@solana/ui/button";
import { useState } from "react";

import { useBooks } from "@/devnet/queries";
import { useSession } from "@/devnet/session-context";
import type { Contact, WalletState } from "./data";
import { type MissingContacts, missingContacts, nextCopyBatch } from "./model/copy-contacts";
import { walletLabel } from "./model/wallet-label";
import type { RowCommands } from "./RowActions";
import { TOUCH_BUTTON } from "./touch";

interface Source {
  name: string;
  vault: string;
  missing: MissingContacts;
}

/// The other bunkers whose books are read and hold an entry that the bunker in use lacks.
function useSources(wallet: WalletState): Source[] {
  const session = useSession();
  const books = useBooks(session.wallets.map((other) => other.vault));

  return session.wallets.flatMap((other, at) => {
    const book: readonly Contact[] | undefined = books[at];
    if (other.vault === wallet.vault || book === undefined) return [];

    const missing = missingContacts(book, wallet.book);
    const empty = missing.copyable.length === 0 && missing.refused.length === 0;
    return empty ? [] : [{ name: walletLabel(other, book).name, vault: other.vault, missing }];
  });
}

const contacts = (count: number) => (count === 1 ? "1 contact" : `${count} contacts`);

function SourceCopy(props: { source: Source; commands: RowCommands }) {
  const { name, missing } = props.source;
  const batch = nextCopyBatch(missing.copyable);
  const naming = namingAction(batch.now, props.commands.context);
  const total = missing.copyable.length;

  return (
    <li className="flex flex-col gap-2xs">
      {naming !== null && (
        <Button
          size="sm"
          variant="secondary"
          className={`self-start ${TOUCH_BUTTON}`}
          onClick={() => props.commands.onStart(naming.placement)}
        >
          {batch.later === 0
            ? `Copy contacts from ${name}`
            : `Copy ${batch.now.length} of ${total} contacts from ${name}`}
        </Button>
      )}
      {batch.later > 0 && (
        <p className="type-body-xs text-subtle">
          One message holds {contacts(batch.now.length)}. Sign it, then copy again for the other{" "}
          {batch.later}.
        </p>
      )}
      {missing.refused.length > 0 && (
        <p className="type-body-xs text-subtle">
          {contacts(missing.refused.length)} of {name} cannot be copied, because the name holds a
          comma: {missing.refused.map((entry) => entry.name).join("; ")}.
        </p>
      )}
    </li>
  );
}

/// The contacts page's action, for a key with more than one bunker.
export function CopyFromAnotherBunker(props: { wallet: WalletState; commands: RowCommands }) {
  const session = useSession();
  const [open, setOpen] = useState(false);
  if (session.wallets.length < 2) return null;

  return (
    <div className="flex flex-col gap-sm">
      <Button
        size="sm"
        variant="ghost"
        trim="start"
        className={`self-start ${TOUCH_BUTTON}`}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        Copy from another bunker
      </Button>
      {open && <CopyContacts {...props} />}
    </div>
  );
}

/// One copy for each other bunker with contacts that this bunker lacks. Names and addresses that
/// this bunker has already stay as they are.
export function CopyContacts(props: { wallet: WalletState; commands: RowCommands }) {
  const sources = useSources(props.wallet);
  if (sources.length === 0)
    return (
      <p className="type-body-sm text-subtle">
        Your other bunkers have no contacts that this one lacks.
      </p>
    );

  return (
    <ul aria-label="Copy contacts" className="flex flex-col gap-sm">
      {sources.map((source) => (
        <SourceCopy key={source.vault} source={source} commands={props.commands} />
      ))}
    </ul>
  );
}
