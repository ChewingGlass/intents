// The owner's cancel of every text that has not run. It moves the bunker's epoch, which moves every
// lane's nonce, so no text that the owner signed before it can run. Kora sponsors it.

import { readBunkerState } from "@/devnet/bunker-state";
import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { signOwnerText } from "@/devnet/owner";
import { checkRevocationNonce, type SubmittedRevocation } from "@/devnet/revocation";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { reviewOwnerAuthorization } from "@/devnet/verifier";

export async function submitCancelUnsentTexts(session: Session): Promise<SubmittedRevocation> {
  const owner = session.owner.account.address;
  const { bunker, vault, epoch } = await readBunkerState(owner);
  const prepared = await serviceCall(() => service.prepareCancel(vault, null, null));
  const review = await reviewOwnerAuthorization(
    { kind: "cancel", owner, vault, cluster: CLUSTER },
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
  await checkRevocationNonce(epoch, review.nonce);
  const ownerSignature = await signOwnerText(session.owner, review);
  const submitted = await serviceCall(() =>
    service.submitCancel(vault, authorization, ownerSignature)
  );
  const signature =
    submitted.signature ?? fail({ kind: "wallet", reason: "The relay sent no cancel." });

  return {
    owner,
    bunker,
    vault,
    nonce: review.nonce,
    ownerSignature,
    signature,
    operation: { kind: "cancel" },
  };
}
