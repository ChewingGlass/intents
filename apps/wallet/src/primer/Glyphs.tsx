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

/// A server with a dashed outline: the service, which nobody trusts.
export const ServiceGlyph = () => (
  <Glyph>
    <rect x="7" y="6" width="34" height="15" rx="3" strokeDasharray="4 3" />
    <rect x="7" y="27" width="34" height="15" rx="3" strokeDasharray="4 3" />
    <path d="M14 13.5h2M14 34.5h2M24 13.5h10M24 34.5h10" />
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

/// A paper plane: the signed sentence and the instructions leave for the chain.
export const SendGlyph = () => (
  <Glyph>
    <path d="M43 5L4 21l15 6 6 15z" />
    <path d="M43 5L19 27" />
  </Glyph>
);
