// The media queries that change what the shell renders, not only how it looks.

import { useSyncExternalStore } from "react";

/// The design system's `lg` breakpoint. From it on, the composer is a column beside the page.
export const WIDE_QUERY = "(min-width: 1024px)";

/// A touch screen. Its person has no keyboard to press the keys that a hint names.
export const COARSE_POINTER_QUERY = "(pointer: coarse)";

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

export const useWide = () => useMediaQuery(WIDE_QUERY);

/// Whether the page names keys, such as "Press Enter to sign". A narrow window with a mouse keeps
/// them.
export const useKeyboardHints = () => !useMediaQuery(COARSE_POINTER_QUERY);
