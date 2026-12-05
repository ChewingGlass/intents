// The card of the command that landed last: its display, how many promises the chain held, what the
// balances did, and the transaction. The balances come from the vault's refresh after the landing,
// so the card reads nothing of its own.

import { RiCheckLine } from "@remixicon/react";

import { short } from "@/addresses";
import { type CommandContext, topActing } from "@/command/context";
import { explorerTransaction } from "@/devnet/config";
import { namedText, nameText, shownName } from "@/names";
import { XRayToggle } from "@/Preview";
import { formatAmount, holdingChanges } from "@/tokens";
import type { LandedCommand } from "./Flow";
import { unitsQuantity } from "./TokenMark";

/// What each inflow received above its minimum, when the landed outputs report the amount.
function aboveMinimum(landed: LandedCommand, context: CommandContext): string[] {
  return landed.received.flatMap(({ movement, amount }) => {
    const minimum = movement.bound;
    if (minimum?.kind !== "units" || amount.units <= minimum.units) return [];

    const above = unitsQuantity(amount.units - minimum.units, amount.decimals);
    const name = nameText(shownName(amount.mint, context.wallet, landed.before));
    return [`${above} ${name} above your minimum`];
  });
}

export function LandedCard(props: {
  landed: LandedCommand;
  context: CommandContext;
  xray: boolean;
  onXRay: (() => void) | null;
}) {
  const { landed, context } = props;
  const changes = holdingChanges(landed.before, topActing(context).holdings);
  const promises = `${landed.promises} of ${landed.promises} ${landed.promises === 1 ? "promise" : "promises"} held onchain`;

  return (
    <div
      aria-live="polite"
      className="flex flex-wrap items-center gap-x-5 gap-y-3.5 rounded-[18px] bg-bk-vault px-5 py-4 text-bk-vault-text"
    >
      <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-bk-brand">
        <RiCheckLine aria-hidden className="size-5 text-[#fff]" />
      </span>
      <div className="flex min-w-0 flex-[1_1_280px] flex-col gap-0.5">
        <span className="font-bk-display text-[18px] font-bold wrap-anywhere">
          {namedText(landed.display, context.wallet, landed.before, landed.addresses)}
        </span>
        <span className="text-[13px] text-bk-vault-subtle">
          {[promises, ...aboveMinimum(landed, context)].join(" · ")}
        </span>
      </div>
      {changes.length > 0 && (
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-[13px] tabular-nums">
          {changes.map((change) => (
            <span key={change.mint}>
              {nameText(shownName(change.mint, context.wallet, landed.before))}{" "}
              <span className="text-bk-vault-subtle">{formatAmount(change.before)} →</span>{" "}
              {formatAmount(change.after)}
            </span>
          ))}
        </div>
      )}
      {landed.signature !== "" && (
        <a
          href={explorerTransaction(landed.signature)}
          className="bk-focus text-[13px] text-bk-mint"
        >
          {short(landed.signature)}
        </a>
      )}
      {props.onXRay !== null && (
        <XRayToggle open={props.xray} onToggle={props.onXRay} tone="text-bk-mint" />
      )}
    </div>
  );
}
