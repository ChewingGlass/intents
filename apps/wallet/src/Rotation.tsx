import { RiAlertFill, RiErrorWarningFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Steps } from "@solana/ui/steps";
import { useMutation } from "@tanstack/react-query";
import type { UiWallet } from "@wallet-standard/ui";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { describeUnknown, fail } from "@/devnet/errors";
import { OWNER_KIND_NAMES, type OwnerSigner } from "@/devnet/owner";
import { migrateOwner, signRotationTestMessage, walletAsNewOwner } from "@/devnet/rotation";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { connectWallet, walletClient } from "@/devnet/wallets";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const STEPS = ["New key", "Test message", "Migrate"];

type Phase =
  | { kind: "choose" }
  | { kind: "test"; signer: OwnerSigner; wallet: UiWallet }
  | { kind: "migrate"; signer: OwnerSigner; wallet: UiWallet };

function stepOf(phase: Phase): number {
  switch (phase.kind) {
    case "choose":
      return 0;
    case "test":
      return 1;
    case "migrate":
      return 2;
    default:
      return phase satisfies never;
  }
}

/// Moves the Vector account to a new Ed25519 key with one `Migrate` that the current owner signs. The
/// account keeps its address, its vault and its scope. A key that proves that it signs comes first.
export function RotationPage(props: {
  onLanded: (landed: Landed) => void;
  onRotated: (session: Session) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "choose" });

  return (
    <Page title="Owner key" description="Move the bunker to a new key.">
      <CurrentOwner />
      <Steps.Root value={stepOf(phase)} aria-label="Rotate the owner key">
        <Steps.List>
          {STEPS.map((title) => (
            <Steps.Item key={title}>
              <Steps.Indicator />
              <Steps.Title>{title}</Steps.Title>
            </Steps.Item>
          ))}
        </Steps.List>
      </Steps.Root>
      {phase.kind === "choose" && (
        <PickWallet onPicked={(signer, wallet) => setPhase({ kind: "test", signer, wallet })} />
      )}
      {phase.kind === "test" && (
        <TestMessage
          signer={phase.signer}
          onSigned={() => setPhase({ kind: "migrate", signer: phase.signer, wallet: phase.wallet })}
        />
      )}
      {phase.kind === "migrate" && (
        <Migrate
          signer={phase.signer}
          wallet={phase.wallet}
          onLanded={props.onLanded}
          onMigrated={props.onRotated}
        />
      )}
    </Page>
  );
}

function CurrentOwner() {
  const { owner } = useSession();

  return (
    <div className="flex flex-col gap-2xs">
      <span className="type-body-sm text-subtle">
        The owner now is {owner.wallet.name}, an {OWNER_KIND_NAMES[owner.kind]} key.
      </span>
      <Address value={owner.address} variant="field" />
    </div>
  );
}

/// The wallets that sign Solana messages. A wallet that holds the current owner's key is refused
/// once it connects, because the account that it connects is only known then.
function PickWallet(props: { onPicked: (signer: OwnerSigner, wallet: UiWallet) => void }) {
  const session = useSession();
  const state = useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
  const wallets = state.wallets.filter((wallet) => wallet.features.includes("solana:signMessage"));
  const picking = useMutation({
    mutationFn: async (wallet: UiWallet) => {
      const signer = await walletAsNewOwner(wallet);
      if (signer.address === session.owner.address)
        fail({ kind: "wallet", reason: `${wallet.name} already owns this bunker.` });

      return { signer, wallet };
    },
    onSuccess: ({ signer, wallet }) => props.onPicked(signer, wallet),
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Choose the wallet</Card.Title>
      <Card.Description>
        The wallet connects beside your current owner. It signs a test message, and then you move
        the bunker to its key. A key on another device needs this page too, so connect it here
        first.
      </Card.Description>
      {wallets.length === 0 && (
        <p className="type-body-sm text-subtle">No Solana wallet found in this browser.</p>
      )}
      <div className="flex flex-wrap gap-xs">
        {wallets.map((wallet) => (
          <Button
            key={wallet.name}
            variant="secondary"
            loading={picking.isPending && picking.variables?.name === wallet.name}
            disabled={picking.isPending}
            onClick={() => picking.mutate(wallet)}
          >
            <img src={wallet.icon} alt="" className="size-icon-md rounded-sm" />
            {wallet.name}
          </Button>
        ))}
      </div>
      {picking.isError && <Failure title="The wallet did not connect" error={picking.error} />}
    </Card.Root>
  );
}

function Failure(props: { title: string; error: unknown }) {
  return (
    <Alert.Root tone="danger">
      <RiErrorWarningFill aria-hidden />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Alert.Title>{props.title}</Alert.Title>
        <Alert.Description>{describeUnknown(props.error)}</Alert.Description>
      </div>
    </Alert.Root>
  );
}

function TestMessage(props: { signer: OwnerSigner; onSigned: () => void }) {
  const signing = useMutation({
    mutationFn: () => signRotationTestMessage(props.signer),
    onSuccess: props.onSigned,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Sign a test message</Card.Title>
      <Card.Description>
        The new key signs a message that moves nothing. You move the bunker only after the key
        proves that it can sign.
      </Card.Description>
      {signing.isError && <Failure title="The test message was not signed" error={signing.error} />}
      <Button className="self-start" loading={signing.isPending} onClick={() => signing.mutate()}>
        {signing.isError ? "Try again" : "Sign the test message"}
      </Button>
    </Card.Root>
  );
}

function Warning(props: { children: ReactNode }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description>{props.children}</Alert.Description>
    </Alert.Root>
  );
}

/// The current owner signs one `Migrate`. A scope that does not permit the Vector intents refuses it.
function Migrate(props: {
  signer: OwnerSigner;
  wallet: UiWallet;
  onLanded: (landed: Landed) => void;
  onMigrated: (session: Session) => void;
}) {
  const session = useSession();
  const migrating = useMutation({
    mutationFn: async () => {
      const moved = await migrateOwner(session, props.signer);
      props.onLanded(landedOnDevnet("Moved the bunker to a new owner key", moved.signature));
      await connectWallet(props.wallet);

      return moved.session;
    },
    onSuccess: props.onMigrated,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Move the bunker to the new key</Card.Title>
      <Card.Description>
        You sign the Vector Migrate intent with the current key. The bunker keeps its address, its
        vault and its scope. The old key stops signing for it as soon as the intent lands.
      </Card.Description>
      <Address value={props.signer.address} variant="field" />
      <Warning>
        Move the private balances of your Privacy Rings first. A ring that the current key opened
        stays with that key.
      </Warning>
      {session.wallet.scope.kind === "shared" && (
        <Warning>
          This bunker is in a shared scope. The scope must allow the Vector Migrate intent, or the
          move is refused.
        </Warning>
      )}
      {migrating.isError && (
        <TransactionFailure error={migrating.error} lead="The migration failed: " />
      )}
      <Button
        className="self-start"
        loading={migrating.isPending}
        onClick={() => migrating.mutate()}
      >
        Move the bunker
      </Button>
    </Card.Root>
  );
}
