// An info icon that holds a short explanation. Hover and keyboard focus show it. A tap or a click pins
// it open until the next tap on the icon, a press outside it, or Escape, because a touch screen has no
// hover. A tap also focuses the icon, so the tooltip's own trigger press must not close it again.

import { RiInformationLine } from "@remixicon/react";
import { Tooltip } from "@solana/ui/tooltip";
import { useId, useState } from "react";

type HintState = "closed" | "shown" | "pinned";

/// The ways out of a pinned hint. A hover or a focus that ends does not close it.
const PINNED_CLOSERS: ReadonlySet<string> = new Set(["outside-press", "escape-key"]);

/// The button is 20px. Its hit area reaches 40px without a change to the row's layout.
const TAP_AREA = "relative after:absolute after:-inset-[10px] after:content-['']";

export function InfoHint(props: { label: string; children: string }) {
  const [state, setState] = useState<HintState>("closed");
  const descriptionId = useId();

  return (
    <Tooltip.Provider>
      <Tooltip.Root
        open={state !== "closed"}
        onOpenChange={(open, details) => {
          if (open) setState((current) => (current === "pinned" ? current : "shown"));
          else if (state !== "pinned" || PINNED_CLOSERS.has(details.reason)) setState("closed");
        }}
      >
        <Tooltip.Trigger
          closeOnClick={false}
          render={
            <button
              type="button"
              aria-label={props.label}
              aria-describedby={descriptionId}
              className={`inline-flex size-icon-md shrink-0 items-center justify-center rounded-full text-subtle outline-none hover:text-strong focus-visible:focus-ring ${TAP_AREA}`}
              onClick={() => setState(state === "pinned" ? "closed" : "pinned")}
            >
              <RiInformationLine aria-hidden className="size-icon-sm" />
            </button>
          }
        />
        <Tooltip.Portal>
          <Tooltip.Positioner collisionPadding={16}>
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
