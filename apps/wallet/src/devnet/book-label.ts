// A label in the owner's own book, written by the offered action that names a row's address. The
// owner signs its text as any other, and the registry refuses a label that the book already holds.

import type { CommandContext } from "@intents/command/context";
import { prepare } from "@intents/command/fill/prepare";
import { displayTitle } from "@intents/command/model/display-words";
import { parse } from "@intents/command/parse";
import {
  type NamedRow,
  namingAction,
  type RowAction,
  type RowAddress,
  rowActions,
} from "@intents/command/row-actions";
import { wordsOf } from "@intents/command/words";

import { type Landed, landedOnDevnet } from "@/data";
import { commandService } from "@/devnet/command-service";
import { fail } from "@/devnet/errors";
import { afterDelayedText } from "@/devnet/guard-schedule";
import { plan, run, signPlanned } from "@/devnet/intent";
import type { Session } from "@/devnet/session";
import { actionDisplay } from "@/model/action-display";

/// Plans the naming command of `row`, has the owner sign its text, and waits until the relay lands it.
/// When new labels wait for the guard's delay, the text starts the wait, and the label waits under
/// Waiting on the overview.
export function labelRow(
  session: Session,
  context: CommandContext,
  row: RowAddress
): Promise<Landed> {
  const naming = rowActions(row, context).find((offered) => offered.names);
  return landedNaming(session, context, naming ?? null);
}

/// Labels every row in one text, which the owner signs once.
export function labelRows(
  session: Session,
  context: CommandContext,
  rows: readonly NamedRow[]
): Promise<Landed> {
  return landedNaming(session, context, namingAction(rows, context));
}

async function landedNaming(
  session: Session,
  context: CommandContext,
  naming: RowAction | null
): Promise<Landed> {
  if (naming === null)
    return fail({
      kind: "wallet",
      reason: "The registry offers no action that labels an address.",
    });

  const parsed = parse(wordsOf(naming.placement.text), context);
  const prepared = await prepare(parsed, context, commandService, session.owner.address);
  if (prepared.kind === "problem") return fail({ kind: "wallet", reason: prepared.message });

  const { intent, newKeys } = prepared.prepared;
  const planned = await plan(intent, session, newKeys);
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, newKeys);

  const display = displayTitle(planned.text.display);
  const definition = parsed.action?.definition;
  if (planned.delayed === undefined || definition === undefined) {
    afterDelayedText(planned, session, display);
    return landedOnDevnet(display, ran.signatures.at(-1) ?? "", planned.text.keptOutputs);
  }

  // The service's display is of the schedule, so the title names the action that waits.
  const waiting = displayTitle([actionDisplay(definition, intent.inputs)]);
  afterDelayedText(planned, session, waiting);
  return landedOnDevnet(`Waiting: ${waiting}`, ran.signatures.at(-1) ?? "", []);
}
