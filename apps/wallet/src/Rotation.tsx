import { RiAlertFill, RiErrorWarningFill } from "@remixicon/react";
import { type Mnemonic, newMnemonic } from "@sdp/owner-keys/mnemonic";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Steps } from "@solana/ui/steps";
import { useMutation } from "@tanstack/react-query";
import type { UiWallet } from "@wallet-standard/ui";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { describeUnknown, fail } from "@/devnet/errors";
import { OWNER_KIND_NAMES } from "@/devnet/owner";
import {
  type NewOwner,
  newOwnerKey,
  reconnectAsNewOwner,
  signRotationTestMessage,
  submitSetOwner,
  walletAsNewOwner,
} from "@/devnet/rotation";
import { useBunkerScope } from "@/devnet/scope";
import { describeScopeWarning, permitsSetOwnerTo, scopeWarnings } from "@/devnet/scope-standing";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { walletClient } from "@/devnet/wallets";
import { WritePhrase } from "@/onboarding/CreateFlow";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { EnterPhrase } from "@/onboarding/RestoreFlow";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

/// A Solana wallet signs with the key that it holds, so its path has no passkey step.
const POST_QUANTUM_STEPS = ["New key", "Passkey", "Test message", "Move the bunker"];
const WALLET_STEPS = ["New key", "Test message", "Move the bunker"];

type Phase =
  | { kind: "choose" }
  | { kind: "write"; mnemonic: Mnemonic }
  | { kind: "enter" }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "pickWallet" }
  | { kind: "test"; newOwner: NewOwner }
  | { kind: "move"; newOwner: NewOwner };

function stepsOf(phase: Phase): string[] {
  switch (phase.kind) {
    case "pickWallet":
      return WALLET_STEPS;
    case "test":
    case "move":
      return phase.newOwner.kind === "wallet" ? WALLET_STEPS : POST_QUANTUM_STEPS;
    case "choose":
    case "write":
    case "enter":
    case "passkey":
      return POST_QUANTUM_STEPS;
    default:
      return assertNever(phase);
  }
}

function stepOf(phase: Phase): number {
  switch (phase.kind) {
    case "choose":
    case "write":
    case "enter":
    case "pickWallet":
      return 0;
    case "passkey":
      return 1;
    case "test":
    case "move":
      return stepsOf(phase).indexOf(phase.kind === "test" ? "Test message" : "Move the bunker");
    default:
      return assertNever(phase);
  }
}

function assertNever(value: never): never {
  throw new Error(`unhandled phase ${JSON.stringify(value)}`);
}

/// Moves the bunker to a new owner key: a post-quantum key or a Solana wallet, whatever the current
/// owner is. The new key signs a test message first, so a key that cannot sign never becomes the
/// owner.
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
          {stepsOf(phase).map((title) => (
            <Steps.Item key={title}>
              <Steps.Indicator />
              <Steps.Title>{title}</Steps.Title>
            </Steps.Item>
          ))}
        </Steps.List>
      </Steps.Root>
      {phase.kind === "choose" && (
        <ChooseKey
          onNew={() => setPhase({ kind: "write", mnemonic: newMnemonic() })}
          onRestore={() => setPhase({ kind: "enter" })}
          onWallet={() => setPhase({ kind: "pickWallet" })}
        />
      )}
      {phase.kind === "pickWallet" && (
        <PickWallet onPicked={(newOwner) => setPhase({ kind: "test", newOwner })} />
      )}
      {phase.kind === "write" && (
        <WritePhrase
          mnemonic={phase.mnemonic}
          onSaved={() => setPhase({ kind: "passkey", mnemonic: phase.mnemonic })}
        />
      )}
      {phase.kind === "enter" && (
        <EnterPhrase onEntered={(mnemonic) => setPhase({ kind: "passkey", mnemonic })} />
      )}
      {phase.kind === "passkey" && (
        <PasskeyStep
          mnemonic={phase.mnemonic}
          slot="next"
          onEnrolled={(enrolled) =>
            setPhase({ kind: "test", newOwner: { kind: "postQuantum", enrolled } })
          }
        />
      )}
      {phase.kind === "test" && (
        <TestMessage
          newOwner={phase.newOwner}
          onSigned={() => setPhase({ kind: "move", newOwner: phase.newOwner })}
        />
      )}
      {phase.kind === "move" && (
        <MoveBunker
          newOwner={phase.newOwner}
          onLanded={props.onLanded}
          onRotated={props.onRotated}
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

function ChooseKey(props: { onNew: () => void; onRestore: () => void; onWallet: () => void }) {
  return (
    <div className="grid gap-md sm:grid-cols-2">
      <Card.Root variant="elevated" size="sm">
        <Card.Title>A post-quantum key</Card.Title>
        <Card.Description>
          An ML-DSA-44 key that this browser keeps behind a passkey. Create one with a new recovery
          phrase, or restore one from its 24 words.
        </Card.Description>
        <div className="flex flex-wrap gap-xs">
          <Button onClick={props.onNew}>Create a new key</Button>
          <Button variant="secondary" onClick={props.onRestore}>
            Restore a key
          </Button>
        </div>
      </Card.Root>
      <Card.Root variant="elevated" size="sm">
        <Card.Title>A Solana wallet</Card.Title>
        <Card.Description>
          The Ed25519 key of a wallet such as Phantom or Solflare. The wallet signs each text.
        </Card.Description>
        <Button className="self-start" variant="secondary" onClick={props.onWallet}>
          Choose a wallet
        </Button>
      </Card.Root>
    </div>
  );
}

/// The wallets that sign Solana messages. A wallet that holds the current owner's key is refused
/// once it connects, because the account that it connects is only known then.
function PickWallet(props: { onPicked: (newOwner: NewOwner) => void }) {
  const session = useSession();
  const state = useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
  const wallets = state.wallets.filter((wallet) => wallet.features.includes("solana:signMessage"));
  const picking = useMutation({
    mutationFn: async (wallet: UiWallet) => {
      const newOwner = await walletAsNewOwner(wallet);
      if (newOwner.kind === "wallet" && newOwner.signer.address === session.owner.address)
        fail({ kind: "wallet", reason: `${wallet.name} already owns this bunker.` });

      return newOwner;
    },
    onSuccess: props.onPicked,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Choose the wallet</Card.Title>
      <Card.Description>
        The wallet connects beside your current owner. The current owner signs the move.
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

function TestMessage(props: { newOwner: NewOwner; onSigned: () => void }) {
  const signing = useMutation({
    mutationFn: () => signRotationTestMessage(props.newOwner),
    onSuccess: props.onSigned,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Sign a test message</Card.Title>
      <Card.Description>
        The new key signs a message that moves nothing. The bunker changes owner only after the new
        key proves that it can sign.
      </Card.Description>
      {signing.isError && <Failure title="The test message was not signed" error={signing.error} />}
      <Button className="self-start" loading={signing.isPending} onClick={() => signing.mutate()}>
        {signing.isError ? "Try again" : "Sign the test message"}
      </Button>
    </Card.Root>
  );
}

function MoveBunker(props: {
  newOwner: NewOwner;
  onLanded: (landed: Landed) => void;
  onRotated: (session: Session) => void;
}) {
  const session = useSession();
  const scope = useBunkerScope(session);
  const warnings = scope === null ? [] : scopeWarnings(scope);
  const { kind } = newOwnerKey(props.newOwner);
  const permitted = scope !== null && permitsSetOwnerTo(scope, kind);
  const moving = useMutation({
    mutationFn: async () => {
      const signature = await submitSetOwner(session, props.newOwner);
      props.onLanded(landedOnDevnet("Moved the bunker to a new owner key", signature));

      return reconnectAsNewOwner(session, props.newOwner);
    },
    onSuccess: props.onRotated,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Move the bunker to the new key</Card.Title>
      <Card.Description>
        You sign the owner.set intent with the current key. The new key owns the bunker once it
        runs, and the page then connects as the new key.
      </Card.Description>
      <Warning>
        Move the private balances of your Privacy Rings first. A ring that the current key opened
        stays with that key.
      </Warning>
      {warnings.map((warning) => (
        <Warning key={warning.kind}>{describeScopeWarning(warning)}</Warning>
      ))}
      {scope !== null && warnings.length === 0 && !permitted && (
        <Warning>This scope does not permit owner.set for an {OWNER_KIND_NAMES[kind]} key.</Warning>
      )}
      {moving.isError && <TransactionFailure error={moving.error} lead="The move failed: " />}
      <Button
        className="self-start"
        loading={moving.isPending}
        disabled={!permitted}
        onClick={() => moving.mutate()}
      >
        Move the bunker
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
