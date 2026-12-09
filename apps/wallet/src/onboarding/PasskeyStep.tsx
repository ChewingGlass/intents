import { RiErrorWarningFill } from "@remixicon/react";
import type { Mnemonic } from "@sdp/owner-keys/mnemonic";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useMutation } from "@tanstack/react-query";

import { describeUnknown } from "@/devnet/errors";
import type { VaultFailure } from "@/devnet/passkey-vault/failure";
import { enrollOwnerKey, forgetOwnerKey, type OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { vaultFailureMessage } from "@/onboarding/vault-failure-message";

/// Creates the passkey for the key of `mnemonic`. The parent drops the mnemonic once it hears
/// `onEnrolled`. A rotation passes its own `enroll`, which keeps the key that signs today.
export function PasskeyStep(props: {
  mnemonic: Mnemonic;
  onEnrolled: (enrolled: OwnerKeyEnrolled) => void;
  enroll?: (mnemonic: Mnemonic) => Promise<OwnerKeyEnrolled | VaultFailure>;
}) {
  const enrolling = useMutation({
    mutationFn: async () => {
      const result = await (props.enroll ?? enrollOwnerKey)(props.mnemonic);
      if (result.kind === "enrolled") props.onEnrolled(result);

      return result;
    },
  });
  const failure = enrolling.data?.kind === "enrolled" ? null : enrolling.data;
  const forgetting = useMutation({
    mutationFn: forgetOwnerKey,
    onSuccess: () => enrolling.reset(),
  });

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Protect the key with a passkey</Card.Title>
      <Card.Description>
        The passkey unlocks the key each time you sign. This browser stores the key only encrypted,
        and never stores your 24 words.
      </Card.Description>
      {failure !== null && failure !== undefined && (
        <Alert.Root tone="danger">
          <RiErrorWarningFill aria-hidden />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>No passkey was created</Alert.Title>
            <Alert.Description>{vaultFailureMessage(failure)}</Alert.Description>
          </div>
          {failure.kind === "already-enrolled" && (
            <Button
              size="sm"
              variant="secondary"
              loading={forgetting.isPending}
              onClick={() => forgetting.mutate()}
            >
              Remove the stored key
            </Button>
          )}
        </Alert.Root>
      )}
      {enrolling.isError && (
        <Alert.Root tone="danger">
          <RiErrorWarningFill aria-hidden />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>No passkey was created</Alert.Title>
            <Alert.Description>{describeUnknown(enrolling.error)}</Alert.Description>
          </div>
        </Alert.Root>
      )}
      <Button
        className="self-start"
        loading={enrolling.isPending}
        onClick={() => enrolling.mutate()}
      >
        Create passkey
      </Button>
    </Card.Root>
  );
}
