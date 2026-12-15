import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { openAnotherBunker } from "@/devnet/open-bunker";
import { useBook } from "@/devnet/queries";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { type IdentityScope, identityScopeOf, OWN_SCOPE, type VectorWallet } from "@/devnet/vector";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

/// The wallets of the owner's key: each Vector account, with the label that its own book gives its
/// vault. The owner opens another at the next index, with its own scope or under the shared scope of
/// the account that acts now.
export function WalletsPage(props: {
  onSwitch: (wallet: VectorWallet) => void;
  onOpened: (session: Session) => void;
}) {
  const session = useSession();
  const [name, setName] = useState("");
  const opening = useMutation({
    mutationFn: (scope: IdentityScope) =>
      openAnotherBunker(session, scope, name.trim() === "" ? undefined : name),
    onSuccess: (opened) => {
      setName("");
      props.onOpened(opened);
    },
  });

  return (
    <Page title="Bunkers" description="The bunkers that your key opens.">
      <Card.Root size="sm" className="min-w-0">
        <List.Root aria-label="Bunkers">
          {session.wallets.map((wallet) => (
            <WalletRow
              key={wallet.address}
              wallet={wallet}
              current={wallet.address === session.wallet.address}
              onSwitch={props.onSwitch}
            />
          ))}
        </List.Root>
        {opening.isError && (
          <TransactionFailure error={opening.error} lead="The bunker was not opened: " />
        )}
        <Field.Root>
          <Field.Label>Name</Field.Label>
          <Input
            id="bunker-name"
            value={name}
            maxLength={30}
            placeholder={`Bunker ${nextIndex(session)}`}
            onChange={(e) => setName(e.target.value)}
          />
          <Field.Description>
            You sign one text that opens the bunker with this name. Anyone can read the name
            onchain.
          </Field.Description>
        </Field.Root>
        <div className="flex flex-wrap gap-2xs">
          <Button
            size="sm"
            variant="secondary"
            loading={opening.isPending}
            onClick={() => opening.mutate(OWN_SCOPE)}
          >
            Open a new bunker
          </Button>
          {session.wallet.scope.kind === "shared" && (
            <Button
              size="sm"
              variant="secondary"
              loading={opening.isPending}
              onClick={() => opening.mutate(identityScopeOf(session.wallet.scope))}
            >
              Open another under this scope
            </Button>
          )}
        </div>
      </Card.Root>
    </Page>
  );
}

/// The index that the next own bunker takes, which names it when the owner types no name.
const nextIndex = (session: Session): number =>
  Math.max(
    -1,
    ...session.wallets.filter((wallet) => wallet.scope.kind === "own").map((wallet) => wallet.index)
  ) + 1;

/// The label of a vault in its own book, or the index that names the account.
export function useWalletLabel(wallet: VectorWallet): string {
  const book = useBook(wallet.vault);
  const own = book.data?.find((entry) => entry.address === wallet.vault);

  return own?.name ?? `Bunker ${wallet.index}`;
}

function WalletRow(props: {
  wallet: VectorWallet;
  current: boolean;
  onSwitch: (wallet: VectorWallet) => void;
}) {
  const label = useWalletLabel(props.wallet);

  return (
    <List.Item>
      <span className="flex min-w-0 flex-1 flex-col gap-2xs">
        <span className="type-body-sm-strong">
          {label}
          {props.wallet.scope.kind === "shared" && <Badge tone="info"> Shared scope</Badge>}
        </span>
        <Address value={props.wallet.vault} />
      </span>
      <Button
        size="xs"
        variant={props.current ? "secondary" : "ghost"}
        disabled={props.current}
        onClick={() => props.onSwitch(props.wallet)}
      >
        {props.current ? "In use" : "Use"}
      </Button>
    </List.Item>
  );
}
