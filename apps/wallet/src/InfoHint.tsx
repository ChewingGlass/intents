// An info icon that holds a short explanation. Hover and keyboard focus open it, and a tap toggles
// it, because a touch screen has no hover.

import { RiInformationLine } from "@remixicon/react";
import { Tooltip } from "@solana/ui/tooltip";
import { useId, useState } from "react";

export function InfoHint(props: { label: string; children: string }) {
  const [open, setOpen] = useState(false);
  const descriptionId = useId();

  return (
    <Tooltip.Provider>
      <Tooltip.Root open={open} onOpenChange={setOpen}>
        <Tooltip.Trigger
          render={
            <button
              type="button"
              aria-label={props.label}
              aria-describedby={descriptionId}
              className="inline-flex size-icon-md items-center justify-center rounded-full text-subtle"
              onClick={() => setOpen(!open)}
            >
              <RiInformationLine aria-hidden className="size-icon-sm" />
            </button>
          }
        />
        <Tooltip.Portal>
          <Tooltip.Positioner>
            <Tooltip.Popup className="max-w-xs">{props.children}</Tooltip.Popup>
          </Tooltip.Positioner>
        </Tooltip.Portal>
      </Tooltip.Root>
      <span id={descriptionId} hidden>
        {props.children}
      </span>
    </Tooltip.Provider>
  );
}
