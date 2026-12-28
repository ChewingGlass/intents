// The one command bar of the app: above the page on a wide screen, a sheet on a narrow one. It stays
// mounted across pages, widths and a closed sheet, so a typed command keeps its steps and preview.
// The design system's drawer renders in a portal, which mounts its content again, so the sheet is
// this one element.

import { RiCloseLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { type KeyboardEvent, type RefObject, useEffect, useRef } from "react";

import type { Acting } from "./acting";
import { PAGE_SIDES } from "./AppFrame";
import type { ComposerState } from "./composer-state";
import type { Landed, WalletState } from "./data";
import { IntentPanel } from "./Intent";

interface Props {
  wide: boolean;
  acting: Acting;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  state: ComposerState;
}

/// Focuses the command box on each request, once the composer shows.
function useFocusRequests(requests: number, frame: RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (requests > 0) frame.current?.querySelector("textarea")?.focus();
  }, [requests, frame]);
}

type Shown = "inline" | "sheet" | "closed";

function shownOf(props: Props): Shown {
  if (props.wide) return "inline";
  return props.state.sheetOpen ? "sheet" : "closed";
}

const FRAME: Record<Shown, string> = {
  inline: `w-full pt-[calc(2*var(--padding-xs))] ${PAGE_SIDES}`,
  sheet:
    "fixed inset-0 z-40 pt-[env(safe-area-inset-top,0px)] pb-[env(safe-area-inset-bottom,0px)] ps-[env(safe-area-inset-left,0px)] pe-[env(safe-area-inset-right,0px)]",
  closed: "hidden",
};

export function Composer(props: Props) {
  const { state } = props;
  const frame = useRef<HTMLElement>(null);
  const shown = shownOf(props);
  useFocusRequests(state.focusRequests, frame);

  // Esc in the command box clears the command, and the box marks the key as spent.
  const onKeyDown = (event: KeyboardEvent) => {
    if (shown === "sheet" && event.key === "Escape" && !event.defaultPrevented) state.closeSheet();
  };

  return (
    <aside
      ref={frame}
      aria-label="Act"
      role={shown === "sheet" ? "dialog" : undefined}
      className={`flex shrink-0 flex-col bg-page ${FRAME[shown]}`}
      onKeyDown={onKeyDown}
    >
      <ComposerHeader {...props} shown={shown} />
      <div
        className={
          shown === "sheet"
            ? "@container min-h-0 flex-1 overflow-y-auto px-lg pb-lg max-sm:px-md"
            : "@container w-full max-w-lg"
        }
      >
        <IntentPanel
          scope={props.acting.scope}
          actingName={props.acting.name}
          wallet={props.wallet}
          onLanded={props.onLanded}
          started={state.started}
        />
      </div>
    </aside>
  );
}

/// The account that acts, and on a sheet the control that closes it.
function ComposerHeader(props: Props & { shown: Shown }) {
  const sheet = props.shown === "sheet";

  return (
    <div className={`flex items-center gap-xs py-sm ${sheet ? "px-lg max-sm:px-md" : ""}`}>
      <p className="min-w-0 flex-1 truncate type-body-xs text-subtle">
        Acting as <span className="text-strong">{props.acting.name}</span>
      </p>
      {sheet && (
        <Button
          variant="ghost"
          size="md"
          aria-label="Close"
          icon={<RiCloseLine />}
          onClick={props.state.closeSheet}
        />
      )}
    </div>
  );
}
