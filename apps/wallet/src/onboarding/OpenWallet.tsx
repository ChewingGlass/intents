import { RiErrorWarningFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Spinner } from "@solana/ui/spinner";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { addressToFund, describeUnknown } from "@/devnet/errors";
import { DEFAULT_WALLET_SCOPE } from "@/devnet/new-wallet";
import type { NewWalletScope } from "@/devnet/scope-choice";
import {
  createPostQuantumWallet,
  POST_QUANTUM_STEPS,
} from "@/onboarding/create-post-quantum-wallet";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { isComplete, ScopeChoice } from "@/onboarding/ScopeChoice";
import { SyncCaveat } from "@/onboarding/SyncCaveat";
import { Panel } from "@/Panel";

/// The step that runs, in one line. The flow's own stepper above already shows where the person is.
function OpeningProgress(props: { step: number }) {
  return (
    <p role="status" className="flex items-center gap-xs type-body-sm text-subtle">
      <Spinner aria-hidden />
      Step {props.step + 1} of {POST_QUANTUM_STEPS.length}: {POST_QUANTUM_STEPS[props.step]}
    </p>
  );
}

/// Connects the key and opens its Vector account. A failed step shows on its row, and a retry goes on
/// from the step that failed.
export function OpenWallet(props: { enrolled: OwnerKeyEnrolled; onDone: () => void }) {
  const [step, setStep] = useState(0);
  const [scope, setScope] = useState<NewWalletScope>(DEFAULT_WALLET_SCOPE);
  const opening = useMutation({
    mutationFn: () => createPostQuantumWallet(props.enrolled.key, setStep, scope),
  });
  const fundAddress = addressToFund(opening.error);

  return (
    <div className="flex flex-col gap-md">
      <SyncCaveat sync={props.enrolled.sync} />
      <Panel variant="elevated" size="sm">
        <Card.Title>Open your bunker</Card.Title>
        <Card.Description>
          Your key is saved in this browser. Choose what your bunker can do, then sign with your
          passkey to open it.
        </Card.Description>
        <ScopeChoice
          value={scope}
          disabled={opening.isPending || opening.isSuccess}
          onChange={setScope}
        />
        {opening.isPending && <OpeningProgress step={step} />}
        {opening.isSuccess && (
          <p role="status" className="type-body-sm text-strong">
            Your bunker is open.
          </p>
        )}
        {opening.isError && (
          <Alert.Root tone="danger">
            <RiErrorWarningFill aria-hidden />
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <Alert.Title>{POST_QUANTUM_STEPS[step]} failed</Alert.Title>
              <Alert.Description>{describeUnknown(opening.error)}</Alert.Description>
              {fundAddress !== null && <Address value={fundAddress} variant="field" />}
            </div>
          </Alert.Root>
        )}
        {opening.isSuccess ? (
          <Button className="self-start" onClick={props.onDone}>
            Go to your bunker
          </Button>
        ) : (
          <div className="flex gap-xs">
            <Button
              loading={opening.isPending}
              disabled={!isComplete(scope)}
              onClick={() => opening.mutate()}
            >
              {opening.isError ? "Try again" : "Open bunker"}
            </Button>
            <Button variant="secondary" disabled={opening.isPending} onClick={props.onDone}>
              Later
            </Button>
          </div>
        )}
      </Panel>
    </div>
  );
}
