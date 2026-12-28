// Whether the composer shows, and the commands that rows start in it. The state lives above the
// routes, so a page change keeps it.

import type { Placement } from "@intents/command/parse";
import { useEffect, useRef, useState } from "react";

export interface ComposerState {
  /// The sheet over the page is open. Only a narrow screen shows the sheet.
  sheetOpen: boolean;
  /// The command that a row started last. Each start is a new value.
  started: Placement | null;
  /// Counts the requests to focus the command box.
  focusRequests: number;
  start: (placement: Placement) => void;
  /// Shows the composer and focuses the command box.
  reveal: () => void;
  closeSheet: () => void;
}

/// The element that had the focus before the sheet opened takes it back when the sheet closes.
function useReturnFocus() {
  const before = useRef<HTMLElement | null>(null);

  return {
    keep: () => {
      if (document.activeElement instanceof HTMLElement) before.current = document.activeElement;
    },
    restore: () => {
      const element = before.current;
      before.current = null;
      if (element?.isConnected) element.focus();
    },
  };
}

/// `wide` tells where the composer is: above the page, or a sheet over it.
export function useComposerState(wide: boolean): ComposerState {
  const [sheetOpen, setSheetOpen] = useState(false);
  const [started, setStarted] = useState<Placement | null>(null);
  const [focusRequests, setFocusRequests] = useState(0);
  const focus = useReturnFocus();

  const show = () => {
    if (wide) return;
    if (!sheetOpen) focus.keep();
    setSheetOpen(true);
  };
  const reveal = () => {
    show();
    setFocusRequests((count) => count + 1);
  };

  useFocusShortcut(reveal);

  return {
    sheetOpen: sheetOpen && !wide,
    started,
    focusRequests,
    start: (placement) => {
      show();
      setStarted({ ...placement });
    },
    reveal,
    closeSheet: () => {
      setSheetOpen(false);
      focus.restore();
    },
  };
}

/// ⌘K or Ctrl+K shows the composer from any page. The command line focuses its own box.
function useFocusShortcut(reveal: () => void) {
  const latest = useRef(reveal);
  latest.current = reveal;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() === "k" && (event.metaKey || event.ctrlKey)) latest.current();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, []);
}
