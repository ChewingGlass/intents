import { Dialog } from "@solana/ui/dialog";
import type { ReactNode } from "react";

/// A run over the page, with what it does as its title. Closing it closes the run.
export function RunDialog(props: { title: string; onClose: () => void; children: ReactNode }) {
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop />
        <Dialog.Popup size="lg">
          <Dialog.Header>
            <Dialog.Title>{props.title}</Dialog.Title>
          </Dialog.Header>
          <div className="flex max-h-[70dvh] min-w-0 flex-col overflow-y-auto">
            {props.children}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
