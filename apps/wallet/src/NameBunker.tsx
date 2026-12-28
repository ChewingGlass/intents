import { persisted } from "@intents/client/persisted";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { useState } from "react";
import { z } from "zod";
import { TOUCH_BUTTON } from "@/touch";
import { NamePrompt, type RowCommands } from "./RowActions";

/// The vault, and the name that the label command starts with. The person can change the name.
interface Unnamed {
  vault: string;
  fallbackName: string;
  commands: RowCommands;
}

/// Starts the label command for the vault's own address, so that the vault's book names it.
export function NameBunkerButton(props: Unnamed) {
  return (
    <NamePrompt
      row={{ kind: "address", address: props.vault, name: props.fallbackName }}
      commands={props.commands}
      text="Name this bunker"
    />
  );
}

const dismissal = (vault: string) =>
  persisted(`intents:name-bunker-dismissed:${vault}`, z.boolean());

/// The offer on the main page. Dismissing it hides it for this vault in this browser.
export function NameBunkerCallout(props: Unnamed) {
  const [dismissed, setDismissed] = useState(() => dismissal(props.vault).read() === true);
  if (dismissed) return null;

  return (
    <Alert.Root tone="info">
      <Alert.Title>This bunker has no name</Alert.Title>
      <Alert.Description>
        Until you name it, what you sign and your activity show its address.
      </Alert.Description>
      <div className="flex gap-xs">
        <NameBunkerButton {...props} />
        <Button
          size="xs"
          variant="ghost"
          className={TOUCH_BUTTON}
          onClick={() => {
            dismissal(props.vault).write(true);
            setDismissed(true);
          }}
        >
          Dismiss
        </Button>
      </div>
    </Alert.Root>
  );
}
