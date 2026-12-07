// The owner's cancel of every text that has not run. It moves the bunker's epoch, which moves every
// lane's nonce, so no text that the owner signed before it can run. Kora sponsors it.

import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { signOwnerText } from "@/devnet/owner";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { reviewOwnerAuthorization } from "@/devnet/verifier";

/// Returns the signature of the cancel's transaction.
export async function cancelUnsentTexts(session: Session): Promise<string> {
  const vault = session.bunker.vault;
  const prepared = await serviceCall(() => service.prepareCancel(vault, null, null));
  const review = await reviewOwnerAuthorization(
    { kind: "cancel", owner: session.owner.account.address, vault, cluster: CLUSTER },
    prepared.text
  );
  if (prepared.authorization.lane !== null || prepared.authorization.nonce !== review.nonce)
    return fail({ kind: "wallet", reason: "The service returned another cancel authorization." });

  const authorization = {
    lane: null,
    nonce: review.nonce,
    execution: RELAY_EXECUTION,
    payers: null,
  };
  const signature = await signOwnerText(session.owner, review);
  const submitted = await serviceCall(() => service.submitCancel(vault, authorization, signature));

  return submitted.signature ?? fail({ kind: "wallet", reason: "The relay sent no cancel." });
}
