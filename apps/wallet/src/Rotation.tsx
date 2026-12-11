import { RiAlertFill, RiErrorWarningFill } from "@remixicon/react";
import { fromBase58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { type Mnemonic, newMnemonic } from "@sdp/owner-keys/mnemonic";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Input } from "@solana/ui/input";
import { Steps } from "@solana/ui/steps";
import { useMutation } from "@tanstack/react-query";
import type { UiWallet } from "@wallet-standard/ui";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { describeUnknown, fail } from "@/devnet/errors";
import { OWNER_KIND_NAMES, type OwnerKind, type OwnerSigner } from "@/devnet/owner";
import type { NewOwnerKey, OwnerProposal } from "@/devnet/proposal-link";
import {
  acceptLink,
  postQuantumNewOwner,
  signRotationTestMessage,
  submitProposal,
  walletAsNewOwner,
} from "@/devnet/rotation";
import { useBunkerScope } from "@/devnet/scope";
import { describeScopeWarning, permitsAdminIntent, scopeWarnings } from "@/devnet/scope-standing";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { walletClient } from "@/devnet/wallets";
import { WritePhrase } from "@/onboarding/CreateFlow";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { EnterPhrase } from "@/onboarding/RestoreFlow";
import { AcceptPanel } from "./AcceptOwner";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const STEPS = ["New key", "Test message", "Propose", "Accept"];

/// A key in this page signs a test message before the proposal. A key on another device signs
/// nothing here, so its proposal follows its address.
type Phase =
  | { kind: "choose" }
  | { kind: "write"; mnemonic: Mnemonic }
  | { kind: "enter" }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "register"; enrolled: OwnerKeyEnrolled }
  | { kind: "pickWallet" }
  | { kind: "elsewhere" }
  | { kind: "test"; signer: OwnerSigner }
  | { kind: "propose"; newOwner: NewOwnerKey; signer: OwnerSigner | null }
  | { kind: "accept"; proposal: OwnerProposal; signer: OwnerSigner | null };

function stepOf(phase: Phase): number {
  switch (phase.kind) {
    case "choose":
    case "write":
    case "enter":
    case "passkey":
    case "register":
    case "pickWallet":
    case "elsewhere":
      return 0;
    case "test":
      return 1;
    case "propose":
      return 2;
    case "accept":
      return 3;
    default:
      return assertNever(phase);
  }
}

function assertNever(value: never): never {
  throw new Error(`unhandled phase ${JSON.stringify(value)}`);
}

const OWNER_KINDS: readonly OwnerKind[] = [OWNER_ED25519, OWNER_ML_DSA_44];

const keyOf = (signer: OwnerSigner): NewOwnerKey => ({
  address: signer.address,
  kind: signer.kind,
});

/// Moves the bunker to a new owner key in two steps. The current owner proposes the key, which lists
/// nothing. The new key then accepts, here or on another device through a link.
export function RotationPage(props: {
  onLanded: (landed: Landed) => void;
  onRotated: (session: Session) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "choose" });
  const tested = (signer: OwnerSigner) => setPhase({ kind: "test", signer });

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
        <ChooseKey
          onNew={() => setPhase({ kind: "write", mnemonic: newMnemonic() })}
          onRestore={() => setPhase({ kind: "enter" })}
          onWallet={() => setPhase({ kind: "pickWallet" })}
          onElsewhere={() => setPhase({ kind: "elsewhere" })}
        />
      )}
      {phase.kind === "pickWallet" && <PickWallet onPicked={tested} />}
      {phase.kind === "elsewhere" && (
        <KeyElsewhere
          onEntered={(newOwner) => setPhase({ kind: "propose", newOwner, signer: null })}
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
          onEnrolled={(enrolled) => setPhase({ kind: "register", enrolled })}
        />
      )}
      {phase.kind === "register" && <RegisterKey enrolled={phase.enrolled} onRegistered={tested} />}
      {phase.kind === "test" && (
        <TestMessage
          signer={phase.signer}
          onSigned={() =>
            setPhase({ kind: "propose", newOwner: keyOf(phase.signer), signer: phase.signer })
          }
        />
      )}
      {phase.kind === "propose" && (
        <Propose
          newOwner={phase.newOwner}
          onLanded={props.onLanded}
          onProposed={(proposal) => setPhase({ kind: "accept", proposal, signer: phase.signer })}
        />
      )}
      {phase.kind === "accept" && (
        <>
          <ShareLink proposal={phase.proposal} />
          <AcceptPanel
            proposal={phase.proposal}
            signer={phase.signer}
            onAccepted={props.onRotated}
          />
        </>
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

function ChooseKey(props: {
  onNew: () => void;
  onRestore: () => void;
  onWallet: () => void;
  onElsewhere: () => void;
}) {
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
          The Ed25519 key of a wallet such as Phantom or Solflare, in this browser or on another
          device. The wallet pays the fee of its accept.
        </Card.Description>
        <div className="flex flex-wrap gap-xs">
          <Button variant="secondary" onClick={props.onWallet}>
            Choose a wallet
          </Button>
          <Button variant="secondary" onClick={props.onElsewhere}>
            A key on another device
          </Button>
        </div>
      </Card.Root>
    </div>
  );
}

/// The wallets that sign Solana messages. A wallet that holds the current owner's key is refused
/// once it connects, because the account that it connects is only known then.
function PickWallet(props: { onPicked: (signer: OwnerSigner) => void }) {
  const session = useSession();
  const state = useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
  const wallets = state.wallets.filter((wallet) => wallet.features.includes("solana:signMessage"));
  const picking = useMutation({
    mutationFn: async (wallet: UiWallet) => {
      const signer = await walletAsNewOwner(wallet);
      if (signer.address === session.owner.address)
        fail({ kind: "wallet", reason: `${wallet.name} already owns this bunker.` });

      return signer;
    },
    onSuccess: props.onPicked,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Choose the wallet</Card.Title>
      <Card.Description>
        The wallet connects beside your current owner. You propose its key, and the wallet then
        accepts the bunker.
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

/// The address of a key that this page does not hold. It accepts on its own device, through the
/// link that the proposal gives.
function KeyElsewhere(props: { onEntered: (newOwner: NewOwnerKey) => void }) {
  const session = useSession();
  const [address, setAddress] = useState("");
  const [kind, setKind] = useState<OwnerKind>(OWNER_ED25519);
  const valid = isAddress(address) && address !== session.owner.address;

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>A key on another device</Card.Title>
      <Card.Description>
        Paste the Solana address of the new key, or the post-quantum address that its device shows.
        The device accepts through a link after you propose the key.
      </Card.Description>
      <Input
        aria-label="Address of the new key"
        value={address}
        placeholder="Paste the address of the new key"
        onChange={(event) => setAddress(event.target.value.trim())}
      />
      <div className="flex flex-wrap gap-xs" role="radiogroup" aria-label="Kind of the new key">
        {OWNER_KINDS.map((option) => (
          <Button
            key={option}
            variant={kind === option ? "primary" : "secondary"}
            role="radio"
            aria-checked={kind === option}
            onClick={() => setKind(option)}
          >
            {OWNER_KIND_NAMES[option]}
          </Button>
        ))}
      </div>
      <Button
        className="self-start"
        disabled={!valid}
        onClick={() => props.onEntered({ address, kind })}
      >
        Continue
      </Button>
    </Card.Root>
  );
}

function isAddress(text: string): boolean {
  try {
    return fromBase58(text).length === 32;
  } catch {
    return false;
  }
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

/// The relay registers the new post-quantum key, because the test message and the accept read its
/// key account onchain.
function RegisterKey(props: {
  enrolled: OwnerKeyEnrolled;
  onRegistered: (signer: OwnerSigner) => void;
}) {
  const registering = useMutation({
    mutationFn: () => postQuantumNewOwner(props.enrolled),
    onSuccess: props.onRegistered,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Register the new key</Card.Title>
      <Card.Description>
        The relay stores the new key with the bunker program and pays its rent.
      </Card.Description>
      {registering.isError && (
        <Failure title="The key was not registered" error={registering.error} />
      )}
      <Button
        className="self-start"
        loading={registering.isPending}
        onClick={() => registering.mutate()}
      >
        {registering.isError ? "Try again" : "Register the key"}
      </Button>
    </Card.Root>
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
        The new key signs a message that moves nothing. You propose the key only after it proves
        that it can sign.
      </Card.Description>
      {signing.isError && <Failure title="The test message was not signed" error={signing.error} />}
      <Button className="self-start" loading={signing.isPending} onClick={() => signing.mutate()}>
        {signing.isError ? "Try again" : "Sign the test message"}
      </Button>
    </Card.Root>
  );
}

function Propose(props: {
  newOwner: NewOwnerKey;
  onLanded: (landed: Landed) => void;
  onProposed: (proposal: OwnerProposal) => void;
}) {
  const session = useSession();
  const scope = useBunkerScope(session);
  const warnings = scope === null ? [] : scopeWarnings(scope);
  const permitted = scope !== null && permitsAdminIntent(scope, "proposeOwner");
  const proposing = useMutation({
    mutationFn: async () => {
      const proposed = await submitProposal(session, props.newOwner);
      props.onLanded(landedOnDevnet("Proposed a new owner key", proposed.signature));

      return proposed.proposal;
    },
    onSuccess: props.onProposed,
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Propose the new key</Card.Title>
      <Card.Description>
        You sign the owner.propose intent with the current key. It moves nothing, and the bunker
        stays yours until the new key accepts within six days. Any later admin change cancels it.
      </Card.Description>
      <Address value={props.newOwner.address} variant="field" />
      <Warning>
        Move the private balances of your Privacy Rings first. A ring that the current key opened
        stays with that key.
      </Warning>
      {warnings.map((warning) => (
        <Warning key={warning.kind}>{describeScopeWarning(warning)}</Warning>
      ))}
      {proposing.isError && (
        <TransactionFailure error={proposing.error} lead="The proposal failed: " />
      )}
      <Button
        className="self-start"
        loading={proposing.isPending}
        disabled={!permitted}
        onClick={() => proposing.mutate()}
      >
        Propose the key
      </Button>
    </Card.Root>
  );
}

/// The link that the new key opens on its own device to accept.
function ShareLink(props: { proposal: OwnerProposal }) {
  const link = acceptLink(props.proposal);
  const copying = useMutation({ mutationFn: () => navigator.clipboard.writeText(link) });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Accept on another device</Card.Title>
      <Card.Description>
        Open this link on the device of the new key. The link names the bunker and the proposal.
      </Card.Description>
      <p className="type-body-sm break-all text-strong">{link}</p>
      <Button className="self-start" variant="secondary" onClick={() => copying.mutate()}>
        {copying.isSuccess ? "Copied" : "Copy the link"}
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
