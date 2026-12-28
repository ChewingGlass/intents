import type { Placement } from "@intents/command/parse";
import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { List } from "@solana/ui/list";
import { useState } from "react";

import { AddContact } from "./AddContact";
import { CopyFromAnotherBunker } from "./CopyContacts";
import type { Landed, WalletState } from "./data";
import { IntentPanel } from "./Intent";
import { PublicLabels } from "./PublicLabels";
import type { RowCommands } from "./RowActions";
import { Page } from "./Shell";

/// What each label kind of the book is, as a person reads it. A kind that the page does not know
/// shows as it is stored.
const KIND_NAMES: Partial<Record<string, string>> = {
  wallet: "Wallet",
  multisig: "Multisig",
  vault: "Vault",
  mint: "Token",
  validator: "Validator",
  pool: "Pool",
  "stake.account": "Stake account",
  "stake.pool": "Stake pool",
  "liquidity.position": "Liquidity position",
};

interface Props {
  wallet: WalletState;
  commands: RowCommands;
  onLanded: (landed: Landed) => void;
}

/// The label book lives onchain, so a new name is a signed command like any other. Texts the wallet
/// signs later print the name instead of the address.
export function ContactsPage(props: Props) {
  const [started, setStarted] = useState<Placement | null>(null);
  const here: RowCommands = { ...props.commands, onStart: setStarted };

  return (
    <Page
      title="Contacts"
      ofBunker
      description="What you sign shows these names instead of addresses."
    >
      <div className="flex flex-col gap-xl">
        <IntentPanel {...props} scope={{ kind: "wallet" }} started={started} onContactsPage />
        <PublicLabels />
        <ContactList wallet={props.wallet} />

        <AddContact
          book={props.wallet.book}
          commands={props.commands}
          offered={props.wallet.offered !== null}
          onLanded={props.onLanded}
        />

        <CopyFromAnotherBunker wallet={props.wallet} commands={here} />
      </div>
    </Page>
  );
}

function ContactList(props: { wallet: WalletState }) {
  if (props.wallet.book.length === 0)
    return <p className="type-body-sm text-subtle">No contacts yet. Add one below.</p>;

  return (
    <List.Root aria-label="Contacts">
      {props.wallet.book.map((entry) => (
        <List.Item key={entry.address}>
          <List.Media>
            <Avatar.Root size="md" color="sky">
              <Avatar.Fallback>{entry.name.slice(0, 1).toUpperCase()}</Avatar.Fallback>
            </Avatar.Root>
          </List.Media>
          <List.Content>
            <List.Title className="flex items-center gap-xs">
              {entry.name}
              <Badge size="sm">{KIND_NAMES[entry.kind] ?? entry.kind}</Badge>
            </List.Title>
            <MultisigAccountFlag address={entry.address} kind={entry.kind} wallet={props.wallet} />
          </List.Content>
          <List.End>
            <Address value={entry.address} />
          </List.End>
        </List.Item>
      ))}
    </List.Root>
  );
}

/// A label of a multisig's account is flagged, because the account cannot receive funds. The
/// multisig's vault, when read, is named as information. The label stays as it is.
export function MultisigAccountFlag(props: { address: string; kind: string; wallet: WalletState }) {
  if (props.kind !== "multisig") return null;

  const multisig = props.wallet.multisigs.find((followed) => followed.address === props.address);
  return (
    <List.Description className="flex flex-wrap items-center gap-2xs">
      <span>
        Multisig account: cannot receive funds.
        {multisig === undefined ? null : (
          <>
            {" Its vault is "}
            <Address value={multisig.vault} />
          </>
        )}
      </span>
    </List.Description>
  );
}
