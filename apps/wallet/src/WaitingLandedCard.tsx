// The card of a run or a cancel that a waiting row signed. It takes the place of the bar's card, so
// the bar's card does not show this landing's change in its balances.

import { short } from "@intents/command/model/addresses";
import { balanceText, type Holding, SOL_DECIMALS } from "@intents/command/model/holdings";
import { RiCheckLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Card } from "@solana/ui/card";
import { Link } from "@solana/ui/link";

import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import { cancelRefund } from "@/model/cancel-refund";
import { namedText } from "@/names";
import { Panel } from "@/Panel";
import { holdingChanges } from "@/tokens";

/// What a waiting row landed: the title of the action, and what the bunker held when it signed.
export interface WaitingLanding {
  title: string;
  /// Whether the text cancels a schedule, whose rent then comes back.
  cancelsSchedule: boolean;
  signature: string;
  before: readonly Holding[];
  /// The text that the owner signed, which states the relay fee.
  text: string;
}

function refundLine(landing: WaitingLanding, after: readonly Holding[]): string | null {
  if (!landing.cancelsSchedule) return null;

  const refund = cancelRefund(landing.before, after, landing.text);

  return refund === null
    ? "The schedule's rent comes back to this bunker."
    : `The schedule's rent came back: ${balanceText(refund, SOL_DECIMALS)} SOL.`;
}

export function WaitingLandedCard(props: { landing: WaitingLanding; wallet: WalletState }) {
  const { landing, wallet } = props;
  const refund = refundLine(landing, wallet.holdings);
  const changes = holdingChanges([...landing.before], wallet.holdings);

  return (
    <Panel
      variant="outlined"
      size="sm"
      render={<section aria-live="polite" aria-label="Waiting action landed" />}
    >
      <div className="flex flex-wrap items-center gap-x-lg gap-y-sm">
        <Avatar.Root size="md" color="green" aria-hidden>
          <Avatar.Fallback>
            <RiCheckLine />
          </Avatar.Fallback>
        </Avatar.Root>
        <Card.Group className="min-w-0 flex-[1_1_280px]">
          <Card.Title className="wrap-anywhere">{namedText(landing.title, wallet)}</Card.Title>
          {refund !== null && <Card.Description>{refund}</Card.Description>}
        </Card.Group>
        {changes.length > 0 && (
          <div className="flex flex-wrap gap-x-md gap-y-2xs type-body-sm text-strong tabular-nums">
            {changes.map((change) => (
              <span key={change.mint}>
                {change.symbol}{" "}
                <span className="text-subtle">{balanceText(change.before, change.decimals)} →</span>{" "}
                {balanceText(change.after, change.decimals)}
              </span>
            ))}
          </div>
        )}
        <Link href={explorerTransaction(landing.signature)} className="type-body-sm">
          {short(landing.signature)}
        </Link>
      </div>
    </Panel>
  );
}
