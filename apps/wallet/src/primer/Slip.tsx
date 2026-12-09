import type { ReactNode } from "react";

const SIZE = {
  lg: "px-lg py-md text-[clamp(1.0625rem,2.2vw,1.375rem)] leading-[1.45]",
  md: "px-md py-sm type-mono-md",
  sm: "px-sm py-xs type-mono-sm",
} as const;

/// One sentence as the owner's wallet shows it. Every picture on the page uses this one shape for
/// the text that the owner signs.
export function Slip(props: { text: string; size: keyof typeof SIZE; children?: ReactNode }) {
  return (
    <div className="primer-slip rounded-item bg-emphasized">
      <p className={`signed-text font-mono text-strong ${SIZE[props.size]}`}>{props.text}</p>
      {props.children}
    </div>
  );
}

export const SENTENCE = "transfer 100 USDC from Vault 0 to Bob";
