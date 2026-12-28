import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useState } from "react";
import { CreateFlow } from "@/onboarding/CreateFlow";
import { RestoreFlow } from "@/onboarding/RestoreFlow";
import { Panel } from "@/Panel";

export type OnboardingMode = "choose" | "create" | "restore";

/// Makes or restores the post-quantum owner key of this browser.
export function Onboarding(props: { start: OnboardingMode; onClose: () => void }) {
  const { onClose } = props;
  const [mode, setMode] = useState<OnboardingMode>(props.start);

  return (
    <div className="mx-auto flex min-h-dvh w-full max-w-lg flex-col gap-xl py-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))]">
      <header className="flex items-center justify-between gap-md">
        <h1 className="type-heading-lg text-strong">Post-quantum key</h1>
        <Button
          variant="ghost"
          size="sm"
          onClick={mode === "choose" ? onClose : () => setMode("choose")}
        >
          {mode === "choose" ? "Back to wallets" : "Back"}
        </Button>
      </header>
      {mode === "choose" && (
        <div className="grid gap-md sm:grid-cols-2">
          <Panel variant="elevated" size="sm">
            <Card.Title>Create a new key</Card.Title>
            <Card.Description>
              Get 24 words to write down, then protect the key with a passkey.
            </Card.Description>
            <Button className="self-start" onClick={() => setMode("create")}>
              Create
            </Button>
          </Panel>
          <Panel variant="elevated" size="sm">
            <Card.Title>Restore a key</Card.Title>
            <Card.Description>
              Enter your 24 words to use your key in this browser.
            </Card.Description>
            <Button className="self-start" variant="secondary" onClick={() => setMode("restore")}>
              Restore
            </Button>
          </Panel>
        </div>
      )}
      {mode === "create" && <CreateFlow onDone={onClose} />}
      {mode === "restore" && <RestoreFlow onDone={onClose} />}
      <p className="mt-auto type-body-xs text-subtle">
        A devnet demo of unaudited programs. Use test tokens only.
      </p>
    </div>
  );
}
