// A change of the bunker's own state is an ordinary intent of the `bunker` organization. The vault is
// its only signer, so the owner signs the text of an `execute` that the relay sends, as for any
// other intent. Each admin intent moves the epoch and every lane.

import type { IntentRequest } from "@sdp/intents-command/fill/prepare";

import { fail } from "@/devnet/errors";
import { plan, run } from "@/devnet/intent";
import { signOwnerText } from "@/devnet/owner";
import type { Session } from "@/devnet/session";

/// Lane 0. An admin intent cancels every other lane, so no lane is better than another.
const ADMIN_LANE = 0;

/// Plans `intent` for the session's vault, has the owner sign its text, and waits until the relay
/// lands it. Returns the signature of the landed transaction.
export async function runAdminIntent(session: Session, intent: IntentRequest): Promise<string> {
  const { bunker, owner } = session;
  const acting = {
    bunker: bunker.bunker,
    vaultIndex: bunker.vaultIndex,
    vault: bunker.vault,
    lane: ADMIN_LANE,
    owner: owner.address,
    relay: bunker.relay,
  };
  const planned = await plan(intent, acting, []);
  const signed = await signOwnerText(owner, planned.authorization, bunker.bunker);
  const ran = await run(planned, signed, []);

  return (
    ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "The relay landed no admin intent." })
  );
}
