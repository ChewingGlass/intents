// The owner's cancel of every text that has not run. It moves the bunker's epoch, which moves every
// lane's nonce, so no text that the owner signed before it can run. Kora sponsors it.

import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { signOwnerText } from "@/devnet/owner";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";

/// Returns the signature of the cancel's transaction.
export async function cancelUnsentTexts(session: Session): Promise<string> {
  const vault = session.bunker.vault;
  const prepared = await serviceCall(() => service.prepareCancel(vault, null, null));
  const signature = await signOwnerText(session.owner, prepared.text);
  const submitted = await serviceCall(() =>
    service.submitCancel(vault, prepared.authorization, signature)
  );

  return submitted.signature ?? fail({ kind: "wallet", reason: "The relay sent no cancel." });
}
