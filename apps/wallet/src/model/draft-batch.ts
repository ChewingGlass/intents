// What the creator of a draft batch can do with it. Squads lets only the creator add transactions, and
// the members vote only after the batch opens.

import type { CommandContext } from "@intents/command/context";
import { valuesPlacement } from "@intents/command/jump";
import { actionsIn, withoutOrganization } from "@intents/command/model/actions";
import type { Placement } from "@intents/command/parse";

import type { BatchProgress, MultisigAccount, Proposal, WalletState } from "@/data";

export interface DraftAction {
  label: string;
  placement: Placement;
}

/// The commands that continue the batch. `context` is the multisig's own, which fills the multisig.
export function draftBatchActions(
  proposal: Proposal,
  batch: BatchProgress,
  multisig: MultisigAccount,
  context: CommandContext<WalletState>
): DraftAction[] {
  const { vault } = context.wallet;
  if (proposal.status !== "draft" || batch.creator !== vault || !multisig.members.includes(vault))
    return [];

  const values = { transactionIndex: proposal.index };
  const actions = actionsIn(context.offered, "multisig");
  const started = (label: string, id: string): DraftAction[] => {
    const action = actions.find((offered) => withoutOrganization(offered.id) === id);
    const placement =
      action === undefined ? null : valuesPlacement(action, values, "transaction", context);
    return placement === null ? [] : [{ label, placement }];
  };

  return [
    ...started("Add a transaction", "multisig.addToBatch"),
    ...(batch.size === 0 ? [] : started("Open for votes", "multisig.activateBatch")),
  ];
}
