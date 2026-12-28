// The last step of the create flow. The page connects the wallet of the new key and opens the
// Vector account that the key owns. The owner approves the account's first text with one passkey
// prompt.

import { base58 } from "@intents/client/encoding";
import { type MlDsa44PublicKey, OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";

import { fail } from "@/devnet/errors";
import { openPostQuantumWallet } from "@/devnet/ml-dsa-44-wallet";
import type { NewWalletScope } from "@/devnet/scope-choice";
import type { Session } from "@/devnet/session";
import { connectWallet, walletClient } from "@/devnet/wallets";
import { OWNER_WALLET_NAME } from "@/onboarding/owner-key";

export const POST_QUANTUM_STEPS = ["Connect the key", "Open the bunker"] as const;

export type PostQuantumKey = Pick<MlDsa44PublicKey, "identity" | "publicKey">;

/// Connects the wallet of `key` as the owner, then opens the account that it owns under `scope`. A
/// reload reconnects the wallet. `onStep` hears the index in `POST_QUANTUM_STEPS` of each step as it
/// starts.
export async function createPostQuantumWallet(
  key: PostQuantumKey,
  onStep: (step: number) => void,
  scope: NewWalletScope
): Promise<Session> {
  const owner = base58(key.identity);
  onStep(0);
  const signer = await connectWallet(ownerWallet());
  if (signer.address !== owner || signer.kind !== OWNER_ML_DSA_44)
    fail({ kind: "wallet", reason: `The ${OWNER_WALLET_NAME} wallet holds a different key.` });

  onStep(1);

  return openPostQuantumWallet(signer, key.publicKey, scope);
}

function ownerWallet() {
  return (
    walletClient.wallet.getState().wallets.find((wallet) => wallet.name === OWNER_WALLET_NAME) ??
    fail({
      kind: "wallet",
      reason: `The ${OWNER_WALLET_NAME} wallet is not available on this page. Reload the page and try again.`,
    })
  );
}
