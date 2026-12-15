import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { List } from "@solana/ui/list";

import { AddContact } from "./AddContact";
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
  return (
    <Page
      title="Contacts"
      description="The texts you sign print these names in place of addresses."
    >
      <div className="flex flex-col gap-xl">
        <IntentPanel {...props} scope={{ kind: "wallet" }} />
        <PublicLabels />

        <AddContact
          book={props.wallet.book}
          commands={props.commands}
          offered={props.wallet.offered !== null}
          onLanded={props.onLanded}
        />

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
                <MultisigVault address={entry.address} wallet={props.wallet} />
              </List.Content>
              <List.End>
                <Address value={entry.address} />
              </List.End>
            </List.Item>
          ))}
        </List.Root>
      </div>
    </Page>
  );
}

/// A followed multisig's vault, which holds its funds. The label names the multisig's account.
function MultisigVault(props: { address: string; wallet: WalletState }) {
  const multisig = props.wallet.multisigs.find((followed) => followed.address === props.address);
  if (multisig === undefined) return null;

  return (
    <List.Description className="flex flex-wrap items-center gap-2xs">
      Vault <Address value={multisig.vault} />
    </List.Description>
  );
}
