// The actions that a row of the page offers for its address, from the offered interfaces only. A
// token fills a slot that takes a mint of no other label kind. A held position fills a slot of its
// own label kind, and a stake account only where the action takes its status. Any address fills a
// list of addresses that follows the verb directly, as in "label <addresses> as <labels>". When a
// list of text follows that list, the row's name fills it as a suggestion that the person can
// change. A row whose label keeps a kind in the book, such as a multisig's, writes that kind in the
// action's option that takes a list of text. A row of values, such as a proposal, offers the
// actions whose every template slot takes one of its values.

import { type Action, actionsIn } from "#/model/actions";
import type { OptionStep, SlotStep } from "#/model/grammar";
import { STAKE_KIND } from "#/model/live";
import { choicesFor, type SlotContext } from "./choices";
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
  if (step.type.labelKind === STAKE_KIND && choice === undefined) return null;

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

/// A row that one naming command names, with its label and the kind that the book keeps for it.
export interface NamedRow {
  address: string;
  name: string;
  bookKind: string;
}

/// One command of the first action that names an address, which names every row, as
/// `label <a>, <b> as <x>, <y> kinds <k>, <l>`. Null when no offered action names an address and
/// keeps its kind.
export function namingAction(rows: readonly NamedRow[], context: CommandContext): RowAction | null {
  const [first] = rows;
  const row: RowAddress = { kind: "address", address: first?.address ?? "", name: null };
  const naming = rowActions(row, context).find((offered) => offered.names);
  if (first === undefined || naming === undefined) return null;

  const { action } = naming;
  const { steps } = action.phrase;
  const at = steps.findIndex((step, index) => step.kind === "slot" && fills(step, index, row));
  const addresses = steps[at];
  const labels = steps.slice(at + 1).find((later) => later.kind === "slot");
  const kinds = kindsOption(action);
  if (addresses?.kind !== "slot" || labels?.kind !== "slot" || kinds === undefined) return null;

  const values = {
    [addresses.key]: rows.map((named) => named.address).join(","),
    [labels.key]: rows.map((named) => named.name).join(","),
    [kinds.slot.key]: rows.map((named) => named.bookKind).join(","),
  };
  const placement = valuesPlacement(action, values, kinds.slot.key, context);

  return placement === null ? null : { action, placement, names: true };
}

/// A row that holds a value of each of several label kinds, such as a proposal: its multisig and its
/// index.
export interface ValuesRow {
  values: Readonly<Record<string, string>>;
}

/// The slot's choice whose value is `value`, by its key, or the value as it is.
function valueKey(step: SlotStep, value: string, slot: SlotContext): string {
  return choicesFor(step, slot).find((candidate) => candidate.value === value)?.key ?? value;
}

function valuesRowAction(
  action: Action,
  row: ValuesRow,
  context: CommandContext
): RowAction | null {
  const slots = action.phrase.steps.filter((step): step is SlotStep => step.kind === "slot");
  const filled = slots.flatMap((step) => {
    const value = step.type.labelKind === null ? undefined : row.values[step.type.labelKind];
    return value === undefined ? [] : [{ step, value }];
  });
  const last = filled.at(-1);
  if (last === undefined || filled.length < slots.length) return null;

  const slot = { context, action, values: {}, acting: topActing(context) };
  const values = Object.fromEntries(
    filled.map(({ step, value }) => [step.key, valueKey(step, value, slot)])
  );
  const placement = valuesPlacement(action, values, last.step.key, context);

  return placement === null ? null : { action, placement, names: false };
}

/// The actions whose template the row's values fill whole, in the order of `actions`, which is the
/// rank order by default. A multisig's page fills the multisig itself, so there the row's index
/// alone fills a vote.
export function valuesRowActions(
  row: ValuesRow,
  context: CommandContext,
  actions: Action[] = rankedActions(
    actionsIn(context.offered, context.scope.kind),
    context,
    topActing(context)
  )
): RowAction[] {
  return actions.flatMap((action) => {
    const offered = valuesRowAction(action, row, context);
    return offered === null ? [] : [offered];
  });
}
