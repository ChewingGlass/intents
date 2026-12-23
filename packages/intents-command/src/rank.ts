// The order of the actions that the bar and the row menus list. The actions that the vault used
// recently come first, the most recent first. Then come the actions whose template slots the
// wallet can fill from its own state, the highest share first. The others keep their order.
//
// The intent slot of a multisig's page counts as filled, because any command fills it. A stored
// command, such as a proposal's, most often pays from the vault that acts. Its list starts with the
// payments, before the recent actions, because those are the actions of another vault.
//
// An address slot with no label kind takes any address. The own book may hold that address or not,
// so such a slot counts as half a slot that the wallet fills. A scope slot also counts as half: each
// wallet has one scope, so a filled one does not say that the person wants the action.

import type { HistoryEntry } from "@intents/client/service";

import type { Action } from "#/model/actions";
import type { SlotStep } from "#/model/grammar";
import { liveEntries } from "#/model/live";
import { withoutVersion } from "#/model/offered";
import { OWN_SCOPE_KIND } from "#/model/slot-type";
import { choicesFor } from "./choices";
import { type Acting, type CommandContext, liveContext } from "./context";
import { sendsFromSigner } from "./outflows";

/// The interfaces of the vault's landed intents, the most recent first, each once.
export function recentInterfaces(entries: readonly HistoryEntry[]): string[] {
  const ids = entries.flatMap((entry) =>
    entry.kind === "intents"
      ? entry.intents.flatMap((intent) =>
          intent.interface === undefined ? [] : [withoutVersion(intent.interface)]
        )
      : []
  );
  return [...new Set(ids)];
}

const ANY_ADDRESS_SHARE = 0.5;
const OWN_SCOPE_SHARE = 0.5;

/// How much of the slot the wallet fills from its own state: a held token and its amount, or a
/// live entry or a book entry of the slot's label kind.
function walletFills(
  step: SlotStep,
  action: Action,
  context: CommandContext,
  acting: Acting
): number {
  const { kind, labelKind } = step.type;
  switch (kind) {
    case "mint":
    case "amount":
      return acting.holdings.length > 0 ? 1 : 0;
    case "address": {
      if (labelKind === null) return context.wallet.book.length > 0 ? ANY_ADDRESS_SHARE : 0;

      if (labelKind === OWN_SCOPE_KIND)
        return context.wallet.ownScope === undefined ? 0 : OWN_SCOPE_SHARE;

      const live = liveEntries(labelKind, liveContext(context, acting, action));
      const booked = context.wallet.book.some((entry) => entry.kind === labelKind);
      return live.length > 0 || booked ? 1 : 0;
    }
    case "integer":
      return choicesFor(step, { context, action, values: {}, acting }).length > 0 ? 1 : 0;
    case "intent":
      return acting.scope === "multisig" ? 1 : 0;
    case "string":
    case "bool":
    case "implementation":
      return 0;
  }
}

function filledShare(action: Action, context: CommandContext, acting: Acting): number {
  const slots = action.phrase.steps.filter((step) => step.kind === "slot");
  const filled = slots.reduce(
    (total, step) => total + walletFills(step, action, context, acting),
    0
  );

  return slots.length === 0 ? 0 : filled / slots.length;
}

/// How far an action is from "send". The payments send a held token to an address, and those of
/// several words are variants of the plain one. The next actions send a held token elsewhere.
function paymentRank(action: Action): number {
  if (!sendsFromSigner(action)) return 3;

  const recipient = action.phrase.steps.some(
    (step) =>
      step.kind === "slot" &&
      step.type.kind === "address" &&
      step.type.labelKind === null &&
      !step.type.list
  );
  if (!recipient) return 2;

  return action.phrase.verb.includes(" ") ? 1 : 0;
}

/// The actions in rank order. A sort is stable, so equal ranks keep the order of `actions`.
export function rankedActions(
  actions: Action[],
  context: CommandContext,
  acting: Acting
): Action[] {
  const ranked = actions.map((action) => ({
    action,
    recent: context.recent.indexOf(action.id),
    share: filledShare(action, context, acting),
    payment: acting.stored === true ? paymentRank(action) : 0,
  }));
  const recentFirst = (one: (typeof ranked)[number], other: (typeof ranked)[number]) =>
    (one.recent === -1 ? 1 : 0) - (other.recent === -1 ? 1 : 0) || one.recent - other.recent;

  return ranked
    .sort(
      (one, other) =>
        one.payment - other.payment || recentFirst(one, other) || other.share - one.share
    )
    .map((entry) => entry.action);
}
