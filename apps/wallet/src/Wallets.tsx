import { MIGRATED_WALLET_WARNING } from "@intents/client/vector-confirmed-wallet";
import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { openAnotherBunker } from "@/devnet/open-bunker";
import { useBook } from "@/devnet/queries";
import { useScope } from "@/devnet/scope";
import { type Session, startsUnasked } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { nextOwnIndex, type VectorWallet } from "@/devnet/vector";
import { Panel } from "@/Panel";
import { type WalletName, walletLabel } from "./model/wallet-label";
import { NameBunkerButton } from "./NameBunker";
import type { RowCommands } from "./RowActions";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

/// The wallets of the owner's key: each Vector account, with the label that its own book gives its
/// vault. The owner opens another at the next index, with its own scope, or following the shared scope
/// that the account that acts now follows.
export function WalletsPage(props: {
  commands: RowCommands;
  onSwitch: (wallet: VectorWallet) => void;
  onOpened: (session: Session) => void;
}) {
  const session = useSession();
  const follows = useScope(session)?.follows ?? null;
  const [name, setName] = useState("");
  const opening = useMutation({
    mutationFn: (followed: string | undefined) =>
      openAnotherBunker(session, followed, name.trim() === "" ? undefined : name),
    onSuccess: (opened) => {
      setName("");
      props.onOpened(opened);
    },
  });

  return (
    <Page title="Bunkers" description="The bunkers that your key opens.">
      <Panel size="sm" className="min-w-0">
        <List.Root aria-label="Bunkers">
          {session.wallets.map((wallet) => (
            <WalletRow
              key={wallet.address}
              wallet={wallet}
              current={wallet.address === session.wallet.address}
              commands={props.commands}
              onSwitch={props.onSwitch}
            />
          ))}
        </List.Root>
      </Panel>
      <Panel size="sm" className="min-w-0" aria-labelledby="new-bunker">
        <h2 id="new-bunker" className="type-heading-xs text-strong">
          Open a new bunker
        </h2>
        {opening.isError && (
          <TransactionFailure error={opening.error} lead="The bunker was not opened: " />
        )}
        <Field.Root>
          <Field.Label>Name of the new bunker</Field.Label>
          <Input
            id="bunker-name"
            value={name}
            maxLength={30}
            placeholder={`Bunker ${nextOwnIndex(session.wallets)}`}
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
            onClick={() => opening.mutate(undefined)}
          >
            Open a new bunker
          </Button>
          {follows !== null && (
            <Button
              size="sm"
              variant="secondary"
              loading={opening.isPending}
              onClick={() => opening.mutate(follows)}
            >
              Open another under this scope
            </Button>
          )}
        </div>
      </Panel>
    </Page>
  );
}

export function useWalletLabel(wallet: VectorWallet): WalletName {
  return walletLabel(wallet, useBook(wallet.vault).data);
}

/// One wallet. The first click on a wallet that must not start by itself shows the warning, and the
/// second click switches.
function WalletRow(props: {
  wallet: VectorWallet;
  current: boolean;
  commands: RowCommands;
  onSwitch: (wallet: VectorWallet) => void;
}) {
  const { owner } = useSession();
  const label = useWalletLabel(props.wallet);
  const [warned, setWarned] = useState(false);
  const select = () =>
    warned || startsUnasked(owner, props.wallet) ? props.onSwitch(props.wallet) : setWarned(true);

  return (
    <List.Item>
      <span className="flex min-w-0 flex-1 flex-col gap-2xs">
        <WalletTitle label={label} />
        <Address value={props.wallet.vault} />
        {props.current && label.kind === "fallback" && (
          <NameBunkerButton
            vault={props.wallet.vault}
            fallbackName={label.name}
            commands={props.commands}
          />
        )}
        {warned && !props.current && (
          <Alert.Root tone="warning">
            <RiAlertFill aria-hidden />
            <Alert.Description>{MIGRATED_WALLET_WARNING}</Alert.Description>
          </Alert.Root>
        )}
      </span>
      <Button
        size="xs"
        variant={props.current ? "secondary" : "ghost"}
        disabled={props.current}
        onClick={select}
      >
        {props.current ? "In use" : warned ? "Use anyway" : "Use"}
      </Button>
    </List.Item>
  );
}

/// A stored label shows as a name. The index name that stands in for a missing label shows dimmed,
/// with a note.
function WalletTitle(props: { label: WalletName }) {
  switch (props.label.kind) {
    case "stored":
    case "unread":
      return <span className="type-body-sm-strong">{props.label.name}</span>;
    case "fallback":
      return (
        <span className="flex flex-wrap items-baseline gap-xs">
          <span className="type-body-sm text-subtle italic">{props.label.name}</span>
          <span className="type-body-xs text-subtle">No name onchain</span>
        </span>
      );
  }

  return assertNever(props.label);
}

function assertNever(value: never): never {
  throw new Error(`Unhandled wallet name ${JSON.stringify(value)}`);
}
