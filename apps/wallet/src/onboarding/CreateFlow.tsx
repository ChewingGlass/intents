import { type Mnemonic, newMnemonic } from "@intents/owner-keys/mnemonic";
import { RiAlertFill } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Checkbox } from "@solana/ui/checkbox";
import { Field } from "@solana/ui/field";
import { Steps } from "@solana/ui/steps";
import { useState } from "react";
import { OpenWallet } from "@/onboarding/OpenWallet";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { RecoveryPhrase } from "@/onboarding/RecoveryPhrase";
import { Panel } from "@/Panel";
import { useStepFocus } from "@/step-focus";

const STEPS = ["Recovery phrase", "Passkey", "Bunker"];

type Phase =
  | { kind: "phrase"; mnemonic: Mnemonic }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "wallet"; enrolled: OwnerKeyEnrolled };

const stepOf = (phase: Phase): number =>
  phase.kind === "phrase" ? 0 : phase.kind === "passkey" ? 1 : 2;

/// Creates a key. The phase holds the mnemonic only until the passkey step ends.
export function CreateFlow({ onDone }: { onDone: () => void }) {
  const [phase, setPhase] = useState<Phase>(() => ({ kind: "phrase", mnemonic: newMnemonic() }));
  const frame = useStepFocus(phase.kind);

  return (
    <div ref={frame} className="flex flex-col gap-xl">
      <Steps.Root value={stepOf(phase)} aria-label="Create a post-quantum key">
        <Steps.List>
          {STEPS.map((title) => (
            <Steps.Item key={title}>
              <Steps.Indicator />
              <Steps.Title>{title}</Steps.Title>
            </Steps.Item>
          ))}
        </Steps.List>
      </Steps.Root>
      {phase.kind === "phrase" && (
        <WritePhrase
          mnemonic={phase.mnemonic}
          onSaved={() => setPhase({ kind: "passkey", mnemonic: phase.mnemonic })}
        />
      )}
      {phase.kind === "passkey" && (
        <PasskeyStep
          mnemonic={phase.mnemonic}
          onEnrolled={(enrolled) => setPhase({ kind: "wallet", enrolled })}
        />
      )}
      {phase.kind === "wallet" && <OpenWallet enrolled={phase.enrolled} onDone={onDone} />}
    </div>
  );
}

export function WritePhrase(props: { mnemonic: Mnemonic; onSaved: () => void }) {
  const [saved, setSaved] = useState(false);

  return (
    <Panel variant="elevated" size="sm">
      <Card.Title>Write down your recovery phrase</Card.Title>
      <Alert.Root tone="warning">
        <RiAlertFill aria-hidden />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <Alert.Title>This page shows the words once</Alert.Title>
          <Alert.Description>
            Write the 24 words on paper, in order. Anyone who has them controls your bunker. If you
            lose them and your passkey, nobody can recover the bunker.
          </Alert.Description>
        </div>
      </Alert.Root>
      <RecoveryPhrase words={props.mnemonic.split(" ")} />
      <Field.Root>
        <Field.Item>
          <Checkbox.Root checked={saved} onCheckedChange={setSaved}>
            <Checkbox.Indicator />
          </Checkbox.Root>
          <Field.Label>I saved these 24 words</Field.Label>
        </Field.Item>
      </Field.Root>
      <Button className="self-start" disabled={!saved} onClick={props.onSaved}>
        Continue
      </Button>
    </Panel>
  );
}
