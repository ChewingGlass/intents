import { RiCheckboxCircleFill } from "@remixicon/react";
import { isValidMnemonic, type Mnemonic, parseMnemonic } from "@sdp/owner-keys/mnemonic";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Steps } from "@solana/ui/steps";
import { Textarea } from "@solana/ui/textarea";
import { useState } from "react";

import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { SyncCaveat } from "@/onboarding/SyncCaveat";

const STEPS = ["Recovery phrase", "Passkey"];
const WORD_COUNT = 24;

type Phase =
  | { kind: "phrase" }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "restored"; enrolled: OwnerKeyEnrolled };

const wordsIn = (text: string): number => text.trim().split(/\s+/).filter(Boolean).length;

/// Restores a key from its words. The words leave the page state once the passkey step ends.
export function RestoreFlow({ onDone }: { onDone: () => void }) {
  const [phase, setPhase] = useState<Phase>({ kind: "phrase" });

  return (
    <div className="flex flex-col gap-xl">
      <Steps.Root value={phase.kind === "phrase" ? 0 : 1} aria-label="Restore a post-quantum key">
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
        <EnterPhrase onEntered={(mnemonic) => setPhase({ kind: "passkey", mnemonic })} />
      )}
      {phase.kind === "passkey" && (
        <PasskeyStep
          mnemonic={phase.mnemonic}
          onEnrolled={(enrolled) => setPhase({ kind: "restored", enrolled })}
        />
      )}
      {phase.kind === "restored" && (
        <div className="flex flex-col gap-md">
          <Alert.Root tone="success">
            <RiCheckboxCircleFill aria-hidden />
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <Alert.Title>Your key is restored</Alert.Title>
              <Alert.Description>It appears in the wallet list.</Alert.Description>
            </div>
          </Alert.Root>
          <SyncCaveat sync={phase.enrolled.sync} />
          <Button className="self-start" onClick={onDone}>
            Done
          </Button>
        </div>
      )}
    </div>
  );
}

function EnterPhrase({ onEntered }: { onEntered: (mnemonic: Mnemonic) => void }) {
  const [text, setText] = useState("");
  const count = wordsIn(text);
  const invalid = count >= WORD_COUNT && !isValidMnemonic(text);

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Enter your recovery phrase</Card.Title>
      <Field.Root invalid={invalid}>
        <Field.Label>Recovery phrase</Field.Label>
        <Textarea
          rows={4}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
        <Field.Description>{count} of 24 words</Field.Description>
        <Field.Error match={invalid}>
          These words are not a valid recovery phrase. Check each word and its order.
        </Field.Error>
      </Field.Root>
      <Button
        className="self-start"
        disabled={!isValidMnemonic(text)}
        onClick={() => {
          onEntered(parseMnemonic(text));
          setText("");
        }}
      >
        Continue
      </Button>
    </Card.Root>
  );
}
