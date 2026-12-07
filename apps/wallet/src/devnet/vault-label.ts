// The owner's own book names a vault that setup opens, so commands and texts name it as the owner
// names any other address. The label is an ordinary `labels.add` text that the owner signs.

import type { CommandContext } from "@sdp/intents-command/context";
import { prepare } from "@sdp/intents-command/fill/prepare";
import { parse } from "@sdp/intents-command/parse";
import { type RowAddress, rowActions } from "@sdp/intents-command/row-actions";
import { wordsOf } from "@sdp/intents-command/words";

import { type Landed, landedOnDevnet } from "@/data";
import { commandService } from "@/devnet/command-service";
import { fail } from "@/devnet/errors";
import { plan, run } from "@/devnet/intent";
import { signOwnerText } from "@/devnet/owner";
import type { Session } from "@/devnet/session";

export const VAULT_LABEL = "my vault";

/// The vault as a row that a label names, with the name that setup gives it.
export const vaultRow = (vault: string): RowAddress => ({
  kind: "address",
  address: vault,
  name: VAULT_LABEL,
});

/// Plans the label command, has the owner sign its text, and waits until the relay lands it.
export async function labelVault(
  session: Session,
  context: CommandContext,
  lane: number
): Promise<Landed> {
  const { bunker, owner } = session;
  const naming = rowActions(vaultRow(bunker.vault), context).find((offered) => offered.names);
  if (naming === undefined)
    return fail({ kind: "wallet", reason: "The registry offers no action that labels the vault." });

  const parsed = parse(wordsOf(naming.placement.text), context);
  const prepared = await prepare(parsed, context, commandService, bunker.relay.feePayer);
  if (prepared.kind === "problem") return fail({ kind: "wallet", reason: prepared.message });

  const { intent, newKeys } = prepared.prepared;
  const acting = { vault: bunker.vault, lane, owner: owner.account.address, relay: bunker.relay };
  const planned = await plan(intent, acting, newKeys);
  const signature = await signOwnerText(owner, planned.authorization);
  const ran = await run(planned, signature, newKeys);

  const display = planned.text.display.join("; ");
  return landedOnDevnet(display, ran.signatures.at(-1) ?? "", planned.text.keptOutputs);
}
