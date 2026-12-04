// The owner's bunker on devnet. The owner's wallet only signs texts. The page's fee payer opens the
// bunker and pays every transaction, so the owner needs no SOL.

import type { Bunker } from "@sdp/intents-client/service";

import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { FeePayer } from "@/devnet/fee-payer";
import { signAndSend } from "@/devnet/send";
import { serviceCall } from "@/devnet/service-call";
import { bunkerAddresses } from "@/devnet/verifier";

const REGISTRATION_POLL_MS = 500;
const REGISTRATION_ATTEMPTS = 40;

/// The owner's bunker, opened when it is new. The service's addresses must equal the ones the page
/// derives.
export async function openBunker(owner: string, payer: FeePayer): Promise<Bunker> {
  const [served, derived] = await Promise.all([
    serviceCall(() => service.bunker(owner)),
    bunkerAddresses(owner),
  ]);

  if (served.bunker !== derived.bunker || served.vault !== derived.vault) {
    fail({
      kind: "wallet",
      reason: "The service names another bunker than the owner's key derives.",
    });
  }

  if (served.walletRegistered) return served;

  const created = await serviceCall(() => service.createBunkerWallet(owner, payer.address));
  if (created.wallet.address !== derived.vault)
    fail({ kind: "wallet", reason: "The setup names another vault." });
  if (created.transaction !== null) await signAndSend(created.transaction, payer);

  for (let attempt = 0; attempt < REGISTRATION_ATTEMPTS; attempt++) {
    const registered = await serviceCall(() => service.bunker(owner));
    if (registered.walletRegistered) return registered;

    await new Promise((resolve) => setTimeout(resolve, REGISTRATION_POLL_MS));
  }

  return fail({ kind: "notOnDevnet", reason: "The bunker's registration has not appeared yet." });
}
