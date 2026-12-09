// The owner key of this browser. The passkey vault holds the encrypted ML-DSA-44 seed, and a kept
// record holds the public identity, so the wallet registers on a later load with no passkey prompt.
// The mnemonic never reaches storage: it goes into `enrollOwnerKey` and the derived seed leaves.

import { derive } from "@sdp/owner-keys/derive";
import type { Mnemonic } from "@sdp/owner-keys/mnemonic";
import { DEFAULT_DERIVATION_PATH } from "@sdp/owner-keys/path";
import { type MlDsa44PublicKey, mlDsa44PublicKey } from "@sdp/owner-keys/signers/ml-dsa-44";
import type { KeySeed } from "@sdp/owner-keys/slip-0174";

import { forgetValue, keepValue, keptValue } from "@/devnet/kept-keys";
import { registerOwnerTextWallet } from "@/devnet/owner-text-wallet";
import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { field } from "@/devnet/passkey-vault/untrusted";
import { enroll, erase, forgetVault, vaultState } from "@/devnet/passkey-vault/vault";
import { confirmTexts } from "@/devnet/signature-confirmation";

/// A slot holds one key of this browser. A rotation enrolls the new key in `next`, so it never
/// overwrites the seed of the key that signs for the bunker today.
export type KeySlot = "current" | "next";

const SLOTS: Record<KeySlot, { walletName: string; vaultName: string }> = {
  current: { walletName: "Post-quantum key", vaultName: "owner-ml-dsa-44" },
  next: { walletName: "Post-quantum key (new)", vaultName: "owner-ml-dsa-44-next" },
};

export const OWNER_WALLET_NAME = SLOTS.current.walletName;

export const walletNameOf = (slot: KeySlot): string => SLOTS[slot].walletName;

const identityRecord = (slot: KeySlot) => `owner-identity:${SLOTS[slot].vaultName}`;
const IDENTITY_LENGTH = 32;

/// Only public parts of the key. Each signature unlocks the seed through the wallet again.
export type OwnerKeyEnrolled = { kind: "enrolled"; key: MlDsa44PublicKey; sync: PasskeySync };

const unregisterWallets: Partial<Record<KeySlot, () => void>> = {};

function registerWallet(slot: KeySlot, identity: Uint8Array): void {
  unregisterWallets[slot] ??= registerOwnerTextWallet({
    name: SLOTS[slot].walletName,
    vaultName: SLOTS[slot].vaultName,
    identity,
    confirm: confirmTexts,
  });
}

/// Stores `seed` under a new passkey and keeps only its public key. The seed is zeroed in every case.
async function sealSeed(slot: KeySlot, seed: KeySeed) {
  try {
    return { key: mlDsa44PublicKey(seed), enrolled: await enroll(SLOTS[slot].vaultName, seed) };
  } finally {
    erase(seed);
  }
}

/// Derives the key of `mnemonic`, stores its seed under a new passkey in `slot` and registers the
/// wallet. A slot that holds a key refuses a second one.
export async function enrollOwnerKey(
  mnemonic: Mnemonic,
  slot: KeySlot = "current"
): Promise<OwnerKeyEnrolled | VaultFailure> {
  const { key, enrolled } = await sealSeed(
    slot,
    derive(mnemonic, "ML-DSA-44", DEFAULT_DERIVATION_PATH)
  );
  if (enrolled.kind !== "enrolled") return enrolled;

  const kept = await keepValue(identityRecord(slot), { identity: key.identity });
  if (kept !== "kept") {
    await forgetVault(SLOTS[slot].vaultName);
    return { kind: "storage-unavailable" };
  }

  registerWallet(slot, key.identity);

  return { kind: "enrolled", key, sync: enrolled.sync };
}

/// Registers the wallet of each slot that an earlier visit enrolled. A browser with no enrolled key
/// registers nothing.
export async function registerKeptOwnerWallet(): Promise<void> {
  await Promise.all(
    (Object.keys(SLOTS) as KeySlot[]).map(async (slot) => {
      const [vault, stored] = await Promise.all([
        vaultState(SLOTS[slot].vaultName),
        keptValue(identityRecord(slot)),
      ]);
      if (vault.kind !== "enrolled" || stored.kind !== "found") return;

      const identity = field(stored.value, "identity");
      if (identity instanceof Uint8Array && identity.length === IDENTITY_LENGTH)
        registerWallet(slot, Uint8Array.from(identity));
    })
  );
}

/// Removes the key of `slot` from this browser. The passkey stays in the authenticator.
export async function forgetOwnerKey(slot: KeySlot = "current"): Promise<boolean> {
  unregisterWallets[slot]?.();
  delete unregisterWallets[slot];

  const [vault, identity] = await Promise.all([
    forgetVault(SLOTS[slot].vaultName),
    forgetValue(identityRecord(slot)),
  ]);

  return vault && identity;
}
