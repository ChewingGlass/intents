// The owner key of this browser. The passkey vault holds the encrypted ML-DSA-44 seed, and a kept
// record holds the public identity, so the wallet registers on a later load with no passkey prompt.
// The mnemonic never reaches storage: it goes into `enrollOwnerKey` and the derived seed leaves.

import { derive } from "@sdp/owner-keys/derive";
import type { Mnemonic } from "@sdp/owner-keys/mnemonic";
import { DEFAULT_DERIVATION_PATH } from "@sdp/owner-keys/path";
import { type MlDsa44Signer, mlDsa44Signer } from "@sdp/owner-keys/signers/ml-dsa-44";

import { forgetValue, keepValue, keptValue } from "@/devnet/kept-keys";
import { registerOwnerTextWallet } from "@/devnet/owner-text-wallet";
import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { field } from "@/devnet/passkey-vault/untrusted";
import { enroll, erase, forgetVault, vaultState } from "@/devnet/passkey-vault/vault";
import { confirmTexts } from "@/devnet/signature-confirmation";

export const OWNER_WALLET_NAME = "Post-quantum key";

const VAULT_NAME = "owner-ml-dsa-44";
const IDENTITY_RECORD = `owner-identity:${VAULT_NAME}`;
const IDENTITY_LENGTH = 32;

export type OwnerKeyEnrolled = { kind: "enrolled"; signer: MlDsa44Signer; sync: PasskeySync };

let unregisterWallet: (() => void) | null = null;

function registerWallet(identity: Uint8Array): void {
  unregisterWallet ??= registerOwnerTextWallet({
    name: OWNER_WALLET_NAME,
    vaultName: VAULT_NAME,
    identity,
    confirm: confirmTexts,
  });
}

/// Derives the key of `mnemonic`, stores its seed under a new passkey and registers the wallet.
export async function enrollOwnerKey(mnemonic: Mnemonic): Promise<OwnerKeyEnrolled | VaultFailure> {
  const seed = derive(mnemonic, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
  const signer = mlDsa44Signer(seed);

  const enrolled = await enroll(VAULT_NAME, seed).finally(() => erase(seed));
  if (enrolled.kind !== "enrolled") return enrolled;

  const kept = await keepValue(IDENTITY_RECORD, { identity: signer.identity });
  if (kept !== "kept") {
    await forgetVault(VAULT_NAME);
    return { kind: "storage-unavailable" };
  }

  registerWallet(signer.identity);

  return { kind: "enrolled", signer, sync: enrolled.sync };
}

/// Registers the wallet of an earlier visit. A browser with no enrolled key registers nothing.
export async function registerKeptOwnerWallet(): Promise<void> {
  const [vault, stored] = await Promise.all([vaultState(VAULT_NAME), keptValue(IDENTITY_RECORD)]);
  if (vault.kind !== "enrolled" || stored.kind !== "found") return;

  const identity = field(stored.value, "identity");
  if (identity instanceof Uint8Array && identity.length === IDENTITY_LENGTH)
    registerWallet(Uint8Array.from(identity));
}

/// Removes the key of this browser. The passkey stays in the authenticator.
export async function forgetOwnerKey(): Promise<boolean> {
  unregisterWallet?.();
  unregisterWallet = null;

  const [vault, identity] = await Promise.all([
    forgetVault(VAULT_NAME),
    forgetValue(IDENTITY_RECORD),
  ]);

  return vault && identity;
}
