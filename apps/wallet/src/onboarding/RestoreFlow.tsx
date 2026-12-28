import { isValidMnemonic, type Mnemonic, parseMnemonic } from "@intents/owner-keys/mnemonic";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Steps } from "@solana/ui/steps";
import { Textarea } from "@solana/ui/textarea";
import { useState } from "react";
import { OpenWallet } from "@/onboarding/OpenWallet";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";
import { PasskeyStep } from "@/onboarding/PasskeyStep";
import { Panel } from "@/Panel";
import { useStepFocus } from "@/step-focus";

const STEPS = ["Recovery phrase", "Passkey", "Bunker"];
const WORD_COUNT = 24;

type Phase =
  | { kind: "phrase" }
  | { kind: "passkey"; mnemonic: Mnemonic }
  | { kind: "wallet"; enrolled: OwnerKeyEnrolled };

const stepOf = (phase: Phase): number =>
  phase.kind === "phrase" ? 0 : phase.kind === "passkey" ? 1 : 2;

const wordsIn = (text: string): number => text.trim().split(/\s+/).filter(Boolean).length;

/// Restores a key from its words, then opens or reconnects its wallet. The words leave the page
/// state once the passkey step ends.
export function RestoreFlow({ onDone }: { onDone: () => void }) {
  const [phase, setPhase] = useState<Phase>({ kind: "phrase" });
  const frame = useStepFocus(phase.kind);

  return (
    <div ref={frame} className="flex flex-col gap-xl">
      <Steps.Root value={stepOf(phase)} aria-label="Restore a post-quantum key">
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
          onEnrolled={(enrolled) => setPhase({ kind: "wallet", enrolled })}
        />
      )}
      {phase.kind === "wallet" && <OpenWallet enrolled={phase.enrolled} onDone={onDone} />}
    </div>
  );
}

export function EnterPhrase({ onEntered }: { onEntered: (mnemonic: Mnemonic) => void }) {
  const [text, setText] = useState("");
  const count = wordsIn(text);
  const invalid = count >= WORD_COUNT && !isValidMnemonic(text);

  return (
    <Panel variant="elevated" size="sm">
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
    </Panel>
  );
}
