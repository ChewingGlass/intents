import type { Wallet } from "@/api";
import { FeePayerField } from "@/components/Field";
import { Notice } from "@/components/Notice";
import type { Hold } from "@/held";

/// What the request still needs before the page sends it. A missing fee payer takes its field here,
/// next to the reason.
export function HeldRequest(props: {
  holds: Hold[];
  wallets: Wallet[];
  feePayer: string;
  onFeePayer: (address: string) => void;
}) {
  if (props.holds.length === 0) return null;

  return (
    <Notice tone="info" title="To send this request:">
      <ul className="flex flex-col gap-2xs">
        {props.holds.map((hold) => (
          <li key={hold.text}>{hold.text}</li>
        ))}
      </ul>
      {props.holds.some((hold) => hold.kind === "feePayer") && (
        <div className="pt-xs">
          <FeePayerField
            wallets={props.wallets}
            value={props.feePayer}
            onChange={props.onFeePayer}
          />
        </div>
      )}
    </Notice>
  );
}
