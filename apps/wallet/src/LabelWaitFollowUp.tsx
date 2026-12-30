// The next step after "Only allow sends to labeled addresses" lands: a label that is added counts for
// that limit at once, so the line offers a delay on new labels, which the button writes in the bar.

import type { CommandContext } from "@intents/command/context";
import type { Placement } from "@intents/command/parse";
import { Button } from "@solana/ui/button";

import type { WalletState } from "@/data";
import { limitsToLabeled, MAKE_LABELS_WAIT, useLabelDelay } from "@/devnet/label-delay";
import { useSession } from "@/devnet/session-context";
import type { LandedCommand } from "@/Flow";
import { placementOf } from "@/scope/commands";

export function LabelWaitFollowUp(props: {
  landed: LandedCommand;
  context: CommandContext<WalletState>;
  onPlace: (placement: Placement) => void;
}) {
  const session = useSession();
  const { scope, vault } = session.wallet;
  const delay = useLabelDelay(scope.address, vault);
  const placement = placementOf(MAKE_LABELS_WAIT, props.context);
  const limited = limitsToLabeled(props.landed.signed.planned.intents, scope.address);
  if (!limited || delay !== 0 || placement === null) return null;

  return (
    <div className="flex flex-wrap items-center justify-between gap-x-sm gap-y-xs rounded-item bg-brand-subtle p-sm">
      <span className="type-body-sm text-strong">
        A label that you add counts for this limit at once. Make new labels wait next.
      </span>
      <Button size="sm" variant="secondary" onClick={() => props.onPlace(placement)}>
        Make new labels wait
      </Button>
    </div>
  );
}
