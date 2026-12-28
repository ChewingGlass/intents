import { RiKey2Line } from "@remixicon/react";
import { AlertDialog } from "@solana/ui/alert-dialog";
import { Button } from "@solana/ui/button";
import { icon } from "@solana/ui/icon";
import { useSyncExternalStore } from "react";

import { shownConfirmation, subscribeToConfirmation } from "@/devnet/signature-confirmation";
import { TextBox } from "./SignedText";

const KeyIcon = icon(RiKey2Line, RiKey2Line);

/// Shows each text that a wallet is about to sign. The wallet asks for the passkey only after the
/// owner approves.
export function SignatureConfirmation() {
  const request = useSyncExternalStore(subscribeToConfirmation, shownConfirmation);

  return (
    <AlertDialog.Root
      open={request !== null}
      onOpenChange={(open) => {
        if (!open) request?.settle(false);
      }}
    >
      <AlertDialog.Portal>
        <AlertDialog.Backdrop />
        <AlertDialog.Popup>
          <div>
            <KeyIcon aria-hidden />
            <AlertDialog.Title>Sign this message?</AlertDialog.Title>
            <AlertDialog.Description>
              Your key signs exactly this message. Your passkey asks you to confirm next.
            </AlertDialog.Description>
            <div className="mt-md flex max-h-80 flex-col gap-xs overflow-auto text-start">
              {request?.texts.map((text, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: the texts never reorder.
                <TextBox key={index} text={text} />
              ))}
            </div>
          </div>
          <AlertDialog.Footer>
            <AlertDialog.Close render={<Button variant="secondary" />}>Cancel</AlertDialog.Close>
            <Button onClick={() => request?.settle(true)}>Sign with passkey</Button>
          </AlertDialog.Footer>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
