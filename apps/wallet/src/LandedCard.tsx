// The card of the command that landed last: its display in the words that the owner typed, how many
// promises the chain held, what the balances did, and the transaction. The balances come from the
// vault's refresh after the landing, so the card reads nothing of its own.

import { type CommandContext, topActing } from "@intents/command/context";
import { short } from "@intents/command/model/addresses";
import { balanceText } from "@intents/command/model/holdings";
import { RiCheckLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Card } from "@solana/ui/card";
import { Link } from "@solana/ui/link";
import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import { typedTitle } from "@/model/display-title";
import { NamedTitle } from "@/NamedText";
import { namedParts, nameText, shownName } from "@/names";
import { Panel } from "@/Panel";
import { XRayToggle } from "@/Preview";
import { holdingChanges } from "@/tokens";
import type { LandedCommand } from "./Flow";
import { unitsQuantity } from "./TokenMark";

/// What each inflow received above its minimum, when the measured outputs report the amount.
function aboveMinimum(landed: LandedCommand, context: CommandContext<WalletState>): string[] {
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
  context: CommandContext<WalletState>;
  xray: boolean;
  onXRay: (() => void) | null;
}) {
  const { landed, context } = props;
  const changes = holdingChanges(landed.before, topActing(context).holdings);
  const title = typedTitle(landed.display, landed.signed.planned.intents, context.wallet);
  const promises = `${landed.promises} of ${landed.promises} ${landed.promises === 1 ? "guarantee" : "guarantees"} held onchain`;

  return (
    <Panel variant="outlined" size="sm" render={<section aria-live="polite" />}>
      <div className="flex flex-wrap items-center gap-x-lg gap-y-sm">
        <Avatar.Root size="md" color="green" aria-hidden>
          <Avatar.Fallback>
            <RiCheckLine />
          </Avatar.Fallback>
        </Avatar.Root>
        <Card.Group className="min-w-0 flex-[1_1_280px]">
          <Card.Title className="wrap-anywhere">
            <NamedTitle
              parts={namedParts(title, context.wallet, landed.before, landed.addresses)}
            />
          </Card.Title>
          <Card.Description>
            {[promises, ...aboveMinimum(landed, context)].join(" · ")}
          </Card.Description>
        </Card.Group>
        {changes.length > 0 && (
          <div className="flex flex-wrap gap-x-md gap-y-2xs type-body-sm text-strong tabular-nums">
            {changes.map((change) => (
              <span key={change.mint}>
                {nameText(shownName(change.mint, context.wallet, landed.before))}{" "}
                <span className="text-subtle">{balanceText(change.before, change.decimals)} →</span>{" "}
                {balanceText(change.after, change.decimals)}
              </span>
            ))}
          </div>
        )}
        {landed.signature !== "" && (
          <Link href={explorerTransaction(landed.signature)} className="type-body-sm">
            {short(landed.signature)}
          </Link>
        )}
        {props.onXRay !== null && <XRayToggle open={props.xray} onToggle={props.onXRay} />}
      </div>
    </Panel>
  );
}
