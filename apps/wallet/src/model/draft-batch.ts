// What the creator of a draft batch can do with it. Squads lets only the creator add transactions, and
// the members vote only after the batch opens.

import type { CommandContext } from "@intents/command/context";
import { valuesPlacement } from "@intents/command/jump";
import { actionsIn, withoutOrganization } from "@intents/command/model/actions";
import type { Placement } from "@intents/command/parse";

import type { MultisigAccount, Proposal, WalletState } from "@/data";

export interface DraftAction {
  label: string;
  placement: Placement;
}

export type DraftVerb = "add" | "open";

/// The verbs that Squads takes from the vault on a draft batch. An empty batch cannot open.
export function draftVerbs(
  proposal: Proposal,
  multisig: MultisigAccount,
  vault: string
): DraftVerb[] {
  const { batch, status } = proposal;
  if (status !== "draft" || batch?.creator !== vault || !multisig.members.includes(vault))
    return [];

  return batch.size === 0 ? ["add"] : ["add", "open"];
}

/// The commands that continue the batch. `context` is the multisig's own, which fills the multisig.
export function draftBatchActions(
  proposal: Proposal,
  multisig: MultisigAccount,
  context: CommandContext<WalletState>
): DraftAction[] {
  const verbs = draftVerbs(proposal, multisig, context.wallet.vault);
  const values = { transactionIndex: proposal.index };
  const actions = actionsIn(context.offered, "multisig");
  const started = (label: string, id: string): DraftAction[] => {
    const action = actions.find((offered) => withoutOrganization(offered.id) === id);
    const placement =
      action === undefined ? null : valuesPlacement(action, values, "transaction", context);
    return placement === null ? [] : [{ label, placement }];
  };

  return [
    ...(verbs.includes("add") ? started("Add a transaction", "multisig.addToBatch") : []),
    ...(verbs.includes("open") ? started("Open for votes", "multisig.activateBatch") : []),
  ];
}
