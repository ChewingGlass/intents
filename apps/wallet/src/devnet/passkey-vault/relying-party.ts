// The relying party of every vault passkey. A passkey works only under the id it was created with.
// Before mainnet, signing moves to a separate signer origin, and `SIGNER_ORIGIN` names its host.

import { CLUSTER, SIGNER_ORIGIN } from "@/devnet/config";
import { signerRpId } from "@/devnet/signer-origin";

export type RelyingParty = { id: string; name: string };

export function relyingParty(): RelyingParty {
  return { id: signerRpId(CLUSTER, SIGNER_ORIGIN, location.hostname), name: "Intents wallet" };
}
