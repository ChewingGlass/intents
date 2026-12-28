import { type RefObject, useEffect, useRef } from "react";

/// The title of a step's card. Each step of a flow puts its card's title first.
const STEP_TITLE = "[data-card-title]";

/// Moves the focus to the title of each new step, so a keyboard or screen-reader person starts on
/// the step that opened. The first step leaves the focus where it is.
export function useStepFocus(step: string): RefObject<HTMLDivElement | null> {
  const frame = useRef<HTMLDivElement>(null);
  const shown = useRef(step);

  useEffect(() => {
    if (shown.current === step) return;

    shown.current = step;
    const title = frame.current?.querySelector<HTMLElement>(STEP_TITLE);
    if (title === null || title === undefined) return;

    title.tabIndex = -1;
    title.focus();
  }, [step]);

  return frame;
}
