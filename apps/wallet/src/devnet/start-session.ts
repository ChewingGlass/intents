import { toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { fail } from "@/devnet/errors";
import { DEFAULT_WALLET_SCOPE, openOrFindWallet } from "@/devnet/new-wallet";
import type { OwnerSigner } from "@/devnet/owner";
import { keptPayer, type PostQuantumAccess } from "@/devnet/payer";
import { fundVault, type Session, type SetupHooks } from "@/devnet/session";
import { keptPublicKey } from "@/onboarding/owner-key";

/// The access of a connected ML-DSA-44 owner: its public key, which the browser kept at enrollment,
/// and the page's payer.
async function postQuantumAccess(owner: OwnerSigner): Promise<PostQuantumAccess> {
  const publicKey = await keptPublicKey(owner.identity);
  if (publicKey === null)
    return fail({
      kind: "wallet",
      reason:
        "This browser kept no public key for the owner. Restore the key from its recovery phrase.",
    });

  return { publicKey: toBase64(publicKey), payer: await keptPayer() };
}

/// The wallet plugin connects the owner before this runs, so the first step is already done. An
/// owner with no account chooses the scope of the first one through `hooks.askScope`.
export async function startSession(owner: OwnerSigner, hooks: SetupHooks): Promise<Session> {
  const access = owner.kind === OWNER_ML_DSA_44 ? await postQuantumAccess(owner) : undefined;

  hooks.onStep(1);
  const session = await openOrFindWallet(owner, access, async (existing) => {
    hooks.onStep(2);

    return existing === null ? hooks.askScope() : DEFAULT_WALLET_SCOPE;
  });
  await fundVault(owner, session.wallet, hooks);

  return session;
}
