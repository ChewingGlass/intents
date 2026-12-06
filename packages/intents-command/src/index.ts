// The public API for a caller that holds a command as text, such as an MCP server. Each function
// takes the text and a `CommandContext` of plain data. The wallet's page also imports the modules
// under these functions by their paths, such as `@sdp/intents-command/suggest`.

import { acceptedRow } from "./accept";
import { type CommandContext, topActing } from "./context";
import { type Fit, fitOf, fitPlacement, needsFit } from "./fill/fit";
import { type Preparation, prepare as prepareParsed } from "./fill/prepare";
import type { CommandService } from "./fill/service";
import type { Action } from "./model/actions";
import { type Parsed, type Placement, parse as parseWords } from "./parse";
import { type Checked, checked, isComplete } from "./problems";
import { rankedActions } from "./rank";
import { type RowAction, type RowAddress, rowActions as rowActionsOf } from "./row-actions";
import { type Hint, hintAt as hintOf } from "./suggest";
import { wordsOf } from "./words";

export interface ReadCommand {
  parsed: Parsed;
  checked: Checked;
  /// The command names an action, and each slot holds a value without a problem.
  complete: boolean;
}

export function parse(text: string, context: CommandContext): ReadCommand {
  const parsed = parseWords(wordsOf(text), context);
  const found = checked(parsed, context);

  return { parsed, checked: found, complete: parsed.action !== null && isComplete(found) };
}

/// What the list offers for the word at `caret`: the slot, its suggestions, and the ghost text.
export function hintAt(text: string, caret: number, context: CommandContext): Hint {
  return hintOf(text, caret, context);
}

/// The command after a suggestion of the hint at `caret` is accepted, as a click on its row writes
/// it. `insert` is the suggestion's `insert`.
export function accept(
  text: string,
  caret: number,
  insert: string,
  context: CommandContext
): Placement {
  return acceptedRow(text, hintOf(text, caret, context), insert, context).placement;
}

/// `actions` in the order that the lists show them. `actionsIn` of `model/actions` gives them.
export function rank(actions: Action[], context: CommandContext): Action[] {
  return rankedActions(actions, context, topActing(context));
}

/// The intent of a complete command, or the problem that stops it. `feePayer` pays the network fee.
export function prepare(
  text: string,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Preparation> {
  return prepareParsed(parseWords(wordsOf(text), context), context, service, feePayer);
}

export interface Fitted {
  fit: Fit;
  /// The command with the one fitting choice written in, or with the option opened for several.
  placement: Placement | null;
}

const NO_FIT: Fitted = { fit: { kind: "none" }, placement: null };

/// The optional input that a listed choice fits, when no implementation applies to the command as
/// `preparation` found it.
export async function fit(
  text: string,
  preparation: Preparation,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Fitted> {
  const parsed = parseWords(wordsOf(text), context);
  if (!needsFit(parsed, preparation)) return NO_FIT;

  const found = await fitOf(parsed, context, service, feePayer);
  return { fit: found, placement: fitPlacement(parsed, found, context) };
}

/// The actions that a token's or a collectible's row offers, each with its command written.
export function rowActions(row: RowAddress, context: CommandContext): RowAction[] {
  return rowActionsOf(row, context);
}
