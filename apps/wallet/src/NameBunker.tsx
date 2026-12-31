import { persisted } from "@intents/client/persisted";
import { OWN_SCOPE_KIND } from "@intents/command/model/slot-type";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { type ReactNode, useState } from "react";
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

/// The offer on the main page. Dismissing it hides it for this vault in this browser.
export function NameBunkerCallout(props: Unnamed) {
  return (
    <NameCallout
      dismissal={`intents:name-bunker-dismissed:${props.vault}`}
      title="This bunker has no name"
    >
      <NameBunkerButton {...props} />
    </NameCallout>
  );
}

/// The bunker's own scope, and the label that the open text of a new bunker writes for it.
interface UnnamedScope {
  scope: string;
  name: string;
  commands: RowCommands;
}

/// The offer for a bunker that opened before the open text labelled its scope. The button places
/// the published label command, which the person can change before signing.
export function NameScopeCallout(props: UnnamedScope) {
  const row = {
    kind: "address" as const,
    address: props.scope,
    name: props.name,
    bookKind: OWN_SCOPE_KIND,
  };

  return (
    <NameCallout
      dismissal={`intents:name-scope-dismissed:${props.scope}`}
      title="This bunker's scope has no name"
    >
      <NamePrompt row={row} commands={props.commands} text="Name the scope" />
    </NameCallout>
  );
}

/// Dismissing the offer hides it for good in this browser, under the key `dismissal`.
function NameCallout(props: { dismissal: string; title: string; children: ReactNode }) {
  const dismissal = persisted(props.dismissal, z.boolean());
  const [dismissed, setDismissed] = useState(() => dismissal.read() === true);
  if (dismissed) return null;

  return (
    <Alert.Root tone="info">
      <Alert.Title>{props.title}</Alert.Title>
      <Alert.Description>What you sign shows its address until you name it.</Alert.Description>
      <div className="flex gap-xs">
        {props.children}
        <Button
          size="xs"
          variant="ghost"
          className={TOUCH_BUTTON}
          onClick={() => {
            dismissal.write(true);
            setDismissed(true);
          }}
        >
          Dismiss
        </Button>
      </div>
    </Alert.Root>
  );
}
