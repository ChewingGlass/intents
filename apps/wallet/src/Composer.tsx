// The one command bar of the app, beside every page. It stays mounted while the person moves
// between pages, so a half-typed command, its steps and its preview stay.

import { RiLayoutRightLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { type RefObject, useEffect, useRef } from "react";

import type { Acting } from "./acting";
import type { ComposerState } from "./composer-state";
import type { Landed, WalletState } from "./data";
import { IntentPanel } from "./Intent";

interface Props {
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

export function Composer(props: Props) {
  const { state } = props;
  const frame = useRef<HTMLElement>(null);
  useFocusRequests(state.focusRequests, frame);

  return (
    <aside
      ref={frame}
      aria-label="Act"
      className={`flex shrink-0 flex-col border-separator bg-page lg:sticky lg:top-0 lg:h-dvh lg:border-s max-lg:border-t ${state.collapsed ? "lg:w-(--layout-sidebar-w-collapsed)" : "lg:w-(--layout-sheet-w)"}`}
    >
      <ComposerHeader {...props} />
      <div
        className={`@container min-h-0 flex-1 overflow-y-auto px-lg pb-lg max-sm:px-md ${state.collapsed ? "lg:hidden" : ""}`}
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

/// The account that acts, and the control that folds the column to a rail and opens it again.
function ComposerHeader(props: Props) {
  const { state } = props;

  return (
    <div className="flex items-center gap-xs px-lg py-sm max-sm:px-md">
      <p
        className={`min-w-0 flex-1 truncate type-body-xs text-subtle ${state.collapsed ? "lg:hidden" : ""}`}
      >
        Acting as <span className="text-strong">{props.acting.name}</span>
      </p>
      <Button
        variant="ghost"
        size="sm"
        className="max-lg:hidden"
        aria-label={state.collapsed ? "Show the command bar" : "Hide the command bar"}
        aria-expanded={!state.collapsed}
        icon={<RiLayoutRightLine />}
        onClick={state.collapsed ? state.reveal : state.collapse}
      />
    </div>
  );
}
