import { RiErrorWarningFill } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Steps } from "@solana/ui/steps";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { CLUSTER } from "@/devnet/config";
import { describeUnknown } from "@/devnet/errors";
import type { Cluster } from "@/devnet/signer-origin";
import {
  createPostQuantumBunker,
  POST_QUANTUM_STEPS,
} from "@/onboarding/create-post-quantum-bunker";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { SyncCaveat } from "@/onboarding/SyncCaveat";

const DEFAULT_SCOPE_PUBLISHERS: Record<Cluster, string> = {
  devnet: "bunker, solana.org, and chewing.glass",
  mainnet: "bunker and solana.org",
};

/// Registers the key and opens its bunker. A failed step shows on its row, and a retry goes on from
/// the step that failed.
export function OpenBunker(props: { enrolled: OwnerKeyEnrolled; onDone: () => void }) {
  const [step, setStep] = useState(0);
  const opening = useMutation({
    mutationFn: () => createPostQuantumBunker(props.enrolled.key, setStep),
  });

  return (
    <div className="flex flex-col gap-md">
      <SyncCaveat sync={props.enrolled.sync} />
      <Card.Root variant="elevated" size="sm">
        <Card.Title>Open your bunker</Card.Title>
        <Card.Description>
          Your key is saved in this browser. The relay registers the key and opens its bunker where
          either is missing, and pays the rent. You approve a new bunker with your passkey. A new
          bunker allows approved intents from {DEFAULT_SCOPE_PUBLISHERS[CLUSTER]}. Add other
          organizations in the Scope settings.
        </Card.Description>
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
            </div>
          </Alert.Root>
        )}
        {opening.isSuccess ? (
          <Button className="self-start" onClick={props.onDone}>
            Go to your bunker
          </Button>
        ) : (
          <div className="flex gap-xs">
            <Button loading={opening.isPending} onClick={() => opening.mutate()}>
              {opening.isError ? "Try again" : "Open bunker"}
            </Button>
            <Button variant="secondary" disabled={opening.isPending} onClick={props.onDone}>
              Later
            </Button>
          </div>
        )}
      </Card.Root>
    </div>
  );
}
