// The media queries that change what the page renders, not only how it looks.

import { useSyncExternalStore } from "react";

/// A touch screen. Its person has no keyboard to press the keys that a hint names.
export const COARSE_POINTER_QUERY = "(pointer: coarse)";

/// A phone: the width below Tailwind's `sm` breakpoint, where the `max-sm:` classes apply.
export const PHONE_QUERY = "(width < 40rem)";

export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (onChange) => {
      const list = matchMedia(query);
      list.addEventListener("change", onChange);
      return () => list.removeEventListener("change", onChange);
    },
    () => matchMedia(query).matches,
    () => false
  );
}

/// Whether the page names keys, such as "Press Enter to sign". A narrow window with a mouse keeps
/// them.
export const useKeyboardHints = () => !useMediaQuery(COARSE_POINTER_QUERY);
