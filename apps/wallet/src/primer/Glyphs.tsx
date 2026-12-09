import type { ReactNode } from "react";

/// A 48-unit line drawing in the current text colour, for one node of the flow.
function Glyph({ children }: { children: ReactNode }) {
  return (
    <svg
      viewBox="0 0 48 48"
      className="size-14 shrink-0"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      {children}
    </svg>
  );
}

/// A catalogue with three drawers: the registry.
export const RegistryGlyph = () => (
  <Glyph>
    <rect x="8" y="5" width="32" height="38" rx="4" />
    <path d="M8 17.5h32M8 30.5h32M20 11h8M20 24h8M20 37h8" />
  </Glyph>
);

/// Three instructions, each a program and its accounts.
export const InstructionsGlyph = () => (
  <Glyph>
    <rect x="5" y="7" width="8" height="8" rx="2" />
    <rect x="5" y="20" width="8" height="8" rx="2" />
    <rect x="5" y="33" width="8" height="8" rx="2" />
    <path d="M18 11h24M18 24h18M18 37h22" />
  </Glyph>
);

/// A pen over a signature line.
export const SignGlyph = () => (
  <Glyph>
    <path d="M30 6l10 10-18 18-12 2 2-12z" />
    <path d="M26 10l10 10" />
    <path d="M6 43c4-3 7 2 11-1s6-2 9 0 6 1 9-1" />
  </Glyph>
);

/// A shield with a check: the chain compares the instructions with the sentence.
export const CheckGlyph = () => (
  <Glyph>
    <path d="M24 4l16 6v12c0 10-7 18-16 22C15 40 8 32 8 22V10z" />
    <path d="M17 24l5 5 9-10" />
  </Glyph>
);

/// A play mark in a circle: the instructions run.
export const RunGlyph = () => (
  <Glyph>
    <circle cx="24" cy="24" r="19" />
    <path d="M20 16l12 8-12 8z" />
  </Glyph>
);
