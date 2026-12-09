// The last step of the create flow. The relay registers the key account, and then opens the bunker
// that the key owns. The owner approves the open text with one passkey prompt. A retry reads the
// key account first, so a registration that landed is not sent again.

import { base58, fromBase64, toBase64 } from "@sdp/intents-client/encoding";
import { type MlDsa44PublicKey, OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { BUNKER_PROGRAM } from "@/data";
import { openThroughRelay, ownerKeyAccount } from "@/devnet/bunker";
import { service } from "@/devnet/config";
import { DevnetError, fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { connectWallet, walletClient } from "@/devnet/wallets";
import { OWNER_WALLET_NAME } from "@/onboarding/owner-key";

export const POST_QUANTUM_STEPS = ["Register the key", "Open the bunker"] as const;

/// The header, the 1,312-byte public key and its 20,544-byte prepared form.
const ML_DSA_44_KEY_ACCOUNT_LEN = 21_864;

export type PostQuantumKey = Pick<MlDsa44PublicKey, "identity" | "publicKey">;

/// Registers `key` with the bunker program where its key account is missing, then opens the bunker
/// that it owns. The page then holds the wallet of the key as the connected owner, so a reload
/// reconnects it. `onStep` hears the index in `POST_QUANTUM_STEPS` of each step as it starts.
export async function createPostQuantumBunker(
  key: PostQuantumKey,
  onStep: (step: number) => void
): Promise<Session> {
  const owner = base58(key.identity);

  onStep(0);
  if (!(await keyRegistered(owner))) await registerKey(owner, key.publicKey);

  onStep(1);
  const signer = await connectWallet(ownerWallet());
  if (signer.address !== owner || signer.kind !== OWNER_ML_DSA_44)
    fail({ kind: "wallet", reason: `${OWNER_WALLET_NAME} holds another key than this one.` });

  return { owner: signer, bunker: await openThroughRelay(signer) };
}

async function keyRegistered(owner: string): Promise<boolean> {
  const account = await accountInfo(await ownerKeyAccount(OWNER_ML_DSA_44, owner));

  return (
    account !== null &&
    account.owner === BUNKER_PROGRAM &&
    fromBase64(account.data[0]).length === ML_DSA_44_KEY_ACCOUNT_LEN
  );
}

/// The service refuses a key account that exists. The RPC can serve an older state than the
/// service's, so that refusal means the registration landed.
async function registerKey(owner: string, publicKey: Uint8Array): Promise<void> {
  try {
    await serviceCall(() => service.registerOwnerKey(OWNER_ML_DSA_44, owner, toBase64(publicKey)));
  } catch (error) {
    const registered =
      error instanceof DevnetError &&
      error.failure.kind === "service" &&
      error.failure.code === "ownerKeyRegistered";
    if (!registered) throw error;
  }
}

function ownerWallet() {
  return (
    walletClient.wallet.getState().wallets.find((wallet) => wallet.name === OWNER_WALLET_NAME) ??
    fail({ kind: "wallet", reason: `${OWNER_WALLET_NAME} is not registered in this page.` })
  );
}
