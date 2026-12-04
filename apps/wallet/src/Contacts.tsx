import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { useState } from "react";

import type { Landed } from "./data";
import { actionOf, EMPTY_SLOTS, type Slots, type WalletState } from "./data";
import { ActionFlow, useFlow } from "./Flow";
import { Page } from "./Shell";

interface Props {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
}

const NAME_ADDRESS = actionOf("contact");

function NewContact(props: Props & { onClose: () => void }) {
  const [slots, setSlots] = useState<Slots>(EMPTY_SLOTS);
  const flow = useFlow({ action: NAME_ADDRESS, slots, ...props });

  return (
    <ActionFlow {...props} action={NAME_ADDRESS} slots={slots} flow={flow} onSlots={setSlots} />
  );
}

/// The label book lives onchain, so a new name is a signed action like any other. Texts the wallet
/// signs later print the name instead of the address.
export function ContactsPage(props: Props) {
  const [adding, setAdding] = useState(false);

  return (
    <Page
      title="Contacts"
      description="The texts you sign print these names in place of addresses."
      actions={
        adding ? undefined : <Button onClick={() => setAdding(true)}>Name an address</Button>
      }
    >
      <div className="flex max-w-sm flex-col gap-xl">
        {adding && <NewContact {...props} onClose={() => setAdding(false)} />}

        <List.Root aria-label="Contacts">
          {props.wallet.book.map((entry) => (
            <List.Item key={entry.address}>
              <List.Media>
                <Avatar.Root size="md" color="sky">
                  <Avatar.Fallback>{entry.name.slice(0, 1).toUpperCase()}</Avatar.Fallback>
                </Avatar.Root>
              </List.Media>
              <List.Content>
                <List.Title>{entry.name}</List.Title>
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
