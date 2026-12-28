import { RiErrorWarningFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Steps } from "@solana/ui/steps";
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
          Your key is saved in this browser. The key opens a bunker that its text verifier checks.
          You approve the bunker with your passkey. A custom list of entries needs one more
          approval.
        </Card.Description>
        <ScopeChoice
          value={scope}
          disabled={opening.isPending || opening.isSuccess}
          onChange={setScope}
        />
        <Steps.Root
          value={opening.isSuccess ? POST_QUANTUM_STEPS.length : step}
          orientation="vertical"
          aria-label="Open your bunker"
        >
          <Steps.List>
            {POST_QUANTUM_STEPS.map((title, index) => (
              <Steps.Item key={title} failed={opening.isError && index === step}>
                <Steps.Indicator />
                <Steps.Title>{title}</Steps.Title>
              </Steps.Item>
            ))}
          </Steps.List>
        </Steps.Root>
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
