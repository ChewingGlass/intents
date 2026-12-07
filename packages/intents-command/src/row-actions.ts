// The actions that a row of the page offers for its address, from the offered interfaces only. A
// token fills a slot that takes a mint of no other label kind. A held position fills a slot of its
// own label kind. Any address fills a list of addresses that follows the verb directly, as in
// "label <addresses> as <labels>". When a list of text follows that list, the row's name fills it as
// a suggestion that the person can change. A row whose label keeps a kind in the book, such as a
// multisig's, writes that kind in the action's option that takes a list of text.

import { type Action, actionsIn } from "#/model/actions";
import type { OptionStep, SlotStep } from "#/model/grammar";
import { choicesFor } from "./choices";
import { type CommandContext, topActing } from "./context";
import { valuesPlacement } from "./jump";
import type { Placement } from "./parse";
import { rankedActions } from "./rank";

export type RowAddress = {
  address: string;
  /** The name that a text slot takes, or null when the row has no name of its own. */
  name: string | null;
  /** The kind that the row's label keeps. Absent takes the action's default kind. */
  bookKind?: string;
} & ({ kind: "token" | "collectible" | "address" } | { kind: "position"; labelKind: string });

export interface RowAction {
  action: Action;
  placement: Placement;
  /** Whether the action gives the address a name, as a label does. */
  names: boolean;
}

/// The label kind of an address slot that takes a mint.
const MINT_KIND = "mint";

function fills(step: SlotStep, at: number, row: RowAddress): boolean {
  const { kind, list, labelKind } = step.type;
  const takesMint = (kind === "mint" && labelKind === null) || labelKind === MINT_KIND;
  const takesAnyAddresses = at === 0 && kind === "address" && list && labelKind === null;

  switch (row.kind) {
    case "token":
      return takesMint || takesAnyAddresses;
    case "collectible":
    case "address":
      return takesAnyAddresses;
    case "position":
      return labelKind === row.labelKind || takesAnyAddresses;
  }
}

/// The option of a naming action that takes the kinds of its labels, as `labels.add` does.
function kindsOption(action: Action): OptionStep | undefined {
  return action.phrase.options.find(
    (option) => option.slot.type.kind === "string" && option.slot.type.list
  );
}

function rowAction(action: Action, row: RowAddress, context: CommandContext): RowAction | null {
  const { steps } = action.phrase;
  const at = steps.findIndex((step, index) => step.kind === "slot" && fills(step, index, row));
  const step = steps[at];
  if (step?.kind !== "slot") return null;

  const slot = { context, action, values: {}, acting: topActing(context) };
  const choice = choicesFor(step, slot).find((candidate) => candidate.value === row.address);
  const filled = { [step.key]: choice?.key ?? row.address };

  const after = steps.slice(at + 1).find((later) => later.kind === "slot");
  const names = after?.type.kind === "string" && after.type.list && step.type.list;
  const text = names && row.name !== null ? after : undefined;
  const named = text === undefined ? filled : { ...filled, [text.key]: row.name ?? "" };
  const kinds = names && row.bookKind !== undefined ? kindsOption(action) : undefined;
  const values = kinds === undefined ? named : { ...named, [kinds.slot.key]: row.bookKind ?? "" };
  const placement = valuesPlacement(action, values, text?.key ?? step.key, context);

  return placement === null ? null : { action, placement, names };
}

/// The actions whose template has a slot that the row's address fills, in the order of `actions`,
/// which is the rank order by default.
export function rowActions(
  row: RowAddress,
  context: CommandContext,
  actions: Action[] = rankedActions(
    actionsIn(context.offered, context.scope.kind),
    context,
    topActing(context)
  )
): RowAction[] {
  return actions.flatMap((action) => {
    const offered = rowAction(action, row, context);
    return offered === null ? [] : [offered];
  });
}
