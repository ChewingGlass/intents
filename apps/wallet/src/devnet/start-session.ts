import { toBase64 } from "@intents/client/encoding";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";

import { fail } from "@/devnet/errors";
import { DEFAULT_WALLET_SCOPE, openOrFindWallet } from "@/devnet/new-wallet";
import { OWNER_ED25519, type Owner, type OwnerSigner } from "@/devnet/owner";
import { keptPayer } from "@/devnet/payer";
import { fundVault, type Session, type SetupHooks } from "@/devnet/session";
import { keptPublicKey } from "@/onboarding/owner-key";

/// The connected owner with what its scheme needs. An ML-DSA-44 owner gets its public key, which the
/// browser kept at enrollment, and the page's payer.
async function ownerOf(signer: OwnerSigner): Promise<Owner> {
  if (signer.kind === OWNER_ED25519) return { ...signer, kind: OWNER_ED25519 };

  const publicKey = await keptPublicKey(signer.identity);
  if (publicKey === null)
    return fail({
      kind: "wallet",
      reason:
        "This browser kept no public key for the owner. Restore the key from its recovery phrase.",
    });

  return {
    ...signer,
    kind: OWNER_ML_DSA_44,
    publicKey: toBase64(publicKey),
    payer: await keptPayer(),
  };
}

/// The wallet plugin connects the owner before this runs, so the first step is already done. An
/// owner with no account chooses the scope of the first one through `hooks.askScope`.
export async function startSession(signer: OwnerSigner, hooks: SetupHooks): Promise<Session> {
  const owner = await ownerOf(signer);

  hooks.onStep(1);
  const session = await openOrFindWallet(owner, async (existing) => {
    hooks.onStep(2);

    return existing === null ? hooks.askScope() : DEFAULT_WALLET_SCOPE;
  });
  await fundVault(owner, session.wallet, hooks);

  return session;
}
