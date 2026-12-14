// A label in the owner's own book, written by the offered action that names a row's address. The
// owner signs its text as any other, and the registry refuses a label that the book already holds.

import type { CommandContext } from "@sdp/intents-command/context";
import { prepare } from "@sdp/intents-command/fill/prepare";
import { parse } from "@sdp/intents-command/parse";
import { type RowAddress, rowActions } from "@sdp/intents-command/row-actions";
import { wordsOf } from "@sdp/intents-command/words";

import { type Landed, landedOnDevnet } from "@/data";
import { commandService } from "@/devnet/command-service";
import { fail } from "@/devnet/errors";
import { plan, run, signPlanned } from "@/devnet/intent";
import type { Session } from "@/devnet/session";

/// Plans the naming command of `row`, has the owner sign its text, and waits until the relay lands it.
export async function labelRow(
  session: Session,
  context: CommandContext,
  row: RowAddress
): Promise<Landed> {
  const naming = rowActions(row, context).find((offered) => offered.names);
  if (naming === undefined)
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

  const display = planned.text.display.join("; ");
  return landedOnDevnet(display, ran.signatures.at(-1) ?? "", planned.text.keptOutputs);
}
