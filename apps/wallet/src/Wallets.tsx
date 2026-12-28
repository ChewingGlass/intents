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
import { useScope } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { nextOwnIndex, type VectorWallet } from "@/devnet/vector";
import { Panel } from "@/Panel";
import { TOUCH_BUTTON } from "@/touch";
import { useGuardedSwitch } from "./BunkerSwitcher";
import { CopyContacts } from "./CopyContacts";
import type { WalletState } from "./data";
import { NameBunkerButton } from "./NameBunker";
import type { RowCommands } from "./RowActions";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";
import { useWalletLabel, WalletTitle } from "./WalletTitle";

/// The wallets of the owner's key: each Vector account, with the label that its own book gives its
/// vault. The owner opens another at the next index, with its own scope, or following the shared scope
/// that the account that acts now follows.
export function WalletsPage(props: {
  /** The bunker in use, which is the new bunker once it opens. */
  wallet: WalletState;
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
    <Page title="Manage bunkers">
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
          <Field.Description>Anyone can see this name.</Field.Description>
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
      {opening.isSuccess && (
        <Panel size="sm" className="min-w-0" aria-labelledby="copy-contacts">
          <h2 id="copy-contacts" className="type-heading-xs text-strong">
            Contacts of the new bunker
          </h2>
          <p className="type-body-sm text-subtle">
            Each bunker has its own contacts. Copy them from another bunker, so what you sign shows
            the same names.
          </p>
          <CopyContacts wallet={props.wallet} commands={props.commands} />
        </Panel>
      )}
    </Page>
  );
}

/// One wallet. The first click on a wallet that must not start by itself shows the warning, and the
/// second click switches.
function WalletRow(props: {
  wallet: VectorWallet;
  current: boolean;
  commands: RowCommands;
  onSwitch: (wallet: VectorWallet) => void;
}) {
  const label = useWalletLabel(props.wallet);
  const { warned, select } = useGuardedSwitch(props.wallet, props.onSwitch);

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
        className={TOUCH_BUTTON}
        variant={props.current ? "secondary" : "ghost"}
        disabled={props.current}
        onClick={select}
      >
        {props.current ? "In use" : warned ? "Use anyway" : "Use"}
      </Button>
    </List.Item>
  );
}
