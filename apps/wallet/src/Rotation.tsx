import { RiAlertFill, RiErrorWarningFill } from "@remixicon/react";
import { type Mnemonic, newMnemonic } from "@sdp/owner-keys/mnemonic";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Steps } from "@solana/ui/steps";
import { useMutation } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { describeUnknown } from "@/devnet/errors";
import { reconnectAsNewOwner, signRotationTestMessage, submitSetOwner } from "@/devnet/rotation";
import { useBunkerScope } from "@/devnet/scope";
import { describeScopeWarning, permitsSetOwnerTo, scopeWarnings } from "@/devnet/scope-standing";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { WritePhrase } from "@/onboarding/CreateFlow";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { EnterPhrase } from "@/onboarding/RestoreFlow";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const STEPS = ["New key", "Passkey", "Test message", "Move the bunker"];

type Phase =
  | { kind: "choose" }
  | { kind: "write"; mnemonic: Mnemonic }
  | { kind: "enter" }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "test"; enrolled: OwnerKeyEnrolled }
  | { kind: "move"; enrolled: OwnerKeyEnrolled };

function stepOf(phase: Phase): number {
  switch (phase.kind) {
    case "choose":
    case "write":
    case "enter":
      return 0;
    case "passkey":
      return 1;
    case "test":
      return 2;
    case "move":
      return 3;
    default:
      return assertNever(phase);
  }
}

function assertNever(value: never): never {
  throw new Error(`unhandled phase ${JSON.stringify(value)}`);
}

/// Moves the bunker to a new owner key. The new key signs a test message first, so a key that
/// cannot sign never becomes the owner.
export function RotationPage(props: {
  onLanded: (landed: Landed) => void;
  onRotated: (session: Session) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "choose" });

  return (
    <Page title="Owner key" description="Move the bunker to a new key.">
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
        <ChooseKey
          onNew={() => setPhase({ kind: "write", mnemonic: newMnemonic() })}
          onRestore={() => setPhase({ kind: "enter" })}
        />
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
          onEnrolled={(enrolled) => setPhase({ kind: "test", enrolled })}
        />
      )}
      {phase.kind === "test" && (
        <TestMessage
          enrolled={phase.enrolled}
          onSigned={() => setPhase({ kind: "move", enrolled: phase.enrolled })}
        />
      )}
      {phase.kind === "move" && (
        <MoveBunker
          enrolled={phase.enrolled}
          onLanded={props.onLanded}
          onRotated={props.onRotated}
        />
      )}
    </Page>
  );
}

function ChooseKey(props: { onNew: () => void; onRestore: () => void }) {
  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Choose the new key</Card.Title>
      <Card.Description>
        Create a key with a new recovery phrase, or restore a key from its 24 words.
      </Card.Description>
      <div className="flex gap-xs">
        <Button onClick={props.onNew}>Create a new key</Button>
        <Button variant="secondary" onClick={props.onRestore}>
          Restore a key
        </Button>
      </div>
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

function TestMessage(props: { enrolled: OwnerKeyEnrolled; onSigned: () => void }) {
  const signing = useMutation({
    mutationFn: () => signRotationTestMessage(props.enrolled),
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
  enrolled: OwnerKeyEnrolled;
  onLanded: (landed: Landed) => void;
  onRotated: (session: Session) => void;
}) {
  const session = useSession();
  const scope = useBunkerScope(session);
  const warnings = scope === null ? [] : scopeWarnings(scope);
  const permitted = scope !== null && permitsSetOwnerTo(scope, OWNER_ML_DSA_44);
  const moving = useMutation({
    mutationFn: async () => {
      const signature = await submitSetOwner(session, props.enrolled);
      props.onLanded(landedOnDevnet("Moved the bunker to a new owner key", signature));

      return reconnectAsNewOwner(session);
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
        <Warning>This scope does not permit owner.set for an ML-DSA-44 key.</Warning>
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
