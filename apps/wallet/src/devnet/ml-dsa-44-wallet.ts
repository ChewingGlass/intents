// An ML-DSA-44 owner's Vector account. The ML-DSA-44 text verifier (`programs/core/text-mldsa44`) holds
// the 1,312-byte key in the account's identity, so no key account exists beside it. The routes take
// `scheme: "mlDsa44"`. The service relays their texts through Kora. The page's payer writes the signature buffer of a text that needs one.

import { toBase64 } from "@intents/client/encoding";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";

import { fail } from "@/devnet/errors";
import { DEFAULT_WALLET_SCOPE, openOrFindWallet } from "@/devnet/new-wallet";
import type { OwnerSigner } from "@/devnet/owner";
import { keptPayer } from "@/devnet/payer";
import type { NewWalletScope } from "@/devnet/scope-choice";
import type { Session } from "@/devnet/session";

/// Opens or finds the Vector account of an ML-DSA-44 owner, and the session that acts as it. The
/// scope of `choice` applies to a new account. The vault stays unfunded until the next connect,
/// which asks for its float, except for the rent of custom entries.
export async function openPostQuantumWallet(
  owner: OwnerSigner,
  publicKey: Uint8Array,
  choice: NewWalletScope = DEFAULT_WALLET_SCOPE
): Promise<Session> {
  if (owner.kind !== OWNER_ML_DSA_44)
    return fail({ kind: "wallet", reason: "This owner does not hold a post-quantum key." });

  return openOrFindWallet(
    {
      ...owner,
      kind: OWNER_ML_DSA_44,
      publicKey: toBase64(publicKey),
      payer: await keptPayer(),
    },
    async () => choice
  );
}
