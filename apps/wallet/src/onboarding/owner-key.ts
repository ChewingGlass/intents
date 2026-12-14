// The owner key of this browser. The passkey vault holds the encrypted ML-DSA-44 seed, and a kept
// record holds the public identity, so the wallet registers on a later load with no passkey prompt.
// The mnemonic never reaches storage: it goes into `enrollOwnerKey` and the derived seed leaves.

import { derive } from "@intents/owner-keys/derive";
import type { Mnemonic } from "@intents/owner-keys/mnemonic";
import { DEFAULT_DERIVATION_PATH } from "@intents/owner-keys/path";
import { type MlDsa44PublicKey, mlDsa44PublicKey } from "@intents/owner-keys/signers/ml-dsa-44";
import type { KeySeed } from "@intents/owner-keys/slip-0174";

import { forgetValue, keepValue, keptValue } from "@/devnet/kept-keys";
import { registerOwnerTextWallet } from "@/devnet/owner-text-wallet";
import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { field } from "@/devnet/passkey-vault/untrusted";
import { enroll, erase, forgetVault, vaultState } from "@/devnet/passkey-vault/vault";
import { confirmTexts } from "@/devnet/signature-confirmation";

/// A browser holds up to two keys, each in its own slot, so a rotation enrolls the new key without
/// overwriting the seed of the key that signs for the wallet today. `current` is the slot that the
/// kept record names, and `next` is the other one. A finished rotation names the other slot.
export type KeySlot = "current" | "next";

type PhysicalSlot = "first" | "second";

const SLOTS: Record<PhysicalSlot, { walletName: string; vaultName: string }> = {
  first: { walletName: "Post-quantum key", vaultName: "owner-ml-dsa-44" },
  second: { walletName: "Post-quantum key (rotated)", vaultName: "owner-ml-dsa-44-next" },
};

export const OWNER_WALLET_NAME = SLOTS.first.walletName;

const ACTIVE_SLOT_RECORD = "owner-active-slot";

async function activeSlot(): Promise<PhysicalSlot> {
  const stored = await keptValue(ACTIVE_SLOT_RECORD);

  return stored.kind === "found" && stored.value === "second" ? "second" : "first";
}

async function physicalSlot(slot: KeySlot): Promise<PhysicalSlot> {
  const active = await activeSlot();
  if (slot === "current") return active;

  return active === "first" ? "second" : "first";
}

export async function walletNameOf(slot: KeySlot): Promise<string> {
  return SLOTS[await physicalSlot(slot)].walletName;
}

const identityRecord = (slot: PhysicalSlot) => `owner-identity:${SLOTS[slot].vaultName}`;
const IDENTITY_LENGTH = 32;
const PUBLIC_KEY_LENGTH = 1312;

/// Only public parts of the key. Each signature unlocks the seed through the wallet again.
export type OwnerKeyEnrolled = { kind: "enrolled"; key: MlDsa44PublicKey; sync: PasskeySync };

const unregisterWallets: Partial<Record<PhysicalSlot, () => void>> = {};

function registerWallet(slot: PhysicalSlot, identity: Uint8Array): void {
  unregisterWallets[slot] ??= registerOwnerTextWallet({
    name: SLOTS[slot].walletName,
    vaultName: SLOTS[slot].vaultName,
    identity,
    confirm: confirmTexts,
  });
}

/// Stores `seed` under a new passkey and keeps only its public key. The seed is zeroed in every case.
async function sealSeed(slot: PhysicalSlot, seed: KeySeed) {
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
  const physical = await physicalSlot(slot);
  const { key, enrolled } = await sealSeed(
    physical,
    derive(mnemonic, "ML-DSA-44", DEFAULT_DERIVATION_PATH)
  );
  if (enrolled.kind !== "enrolled") return enrolled;

  const kept = await keepValue(identityRecord(physical), {
    identity: key.identity,
    publicKey: key.publicKey,
  });
  if (kept !== "kept") {
    await forgetVault(SLOTS[physical].vaultName);
    return { kind: "storage-unavailable" };
  }

  registerWallet(physical, key.identity);

  return { kind: "enrolled", key, sync: enrolled.sync };
}

/// Registers the wallet of each slot that an earlier visit enrolled. A browser with no enrolled key
/// registers nothing.
export async function registerKeptOwnerWallet(): Promise<void> {
  await Promise.all(
    (Object.keys(SLOTS) as PhysicalSlot[]).map(async (slot) => {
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

/// The public key that an enrollment kept for `identity`, or `null` when this browser holds none.
/// The routes name an ML-DSA-44 owner by its key, and the wallet reports only the hash.
export async function keptPublicKey(identity: Uint8Array): Promise<Uint8Array | null> {
  const found = await Promise.all(
    (Object.keys(SLOTS) as PhysicalSlot[]).map(async (slot) => {
      const stored = await keptValue(identityRecord(slot));
      if (stored.kind !== "found") return null;

      const kept = field(stored.value, "identity");
      const publicKey = field(stored.value, "publicKey");
      const same =
        kept instanceof Uint8Array &&
        kept.length === identity.length &&
        kept.every((byte, index) => byte === identity[index]);

      return same && publicKey instanceof Uint8Array && publicKey.length === PUBLIC_KEY_LENGTH
        ? publicKey
        : null;
    })
  );

  return found.find((publicKey) => publicKey !== null) ?? null;
}

async function forgetSlot(slot: PhysicalSlot): Promise<boolean> {
  unregisterWallets[slot]?.();
  delete unregisterWallets[slot];

  const [vault, identity] = await Promise.all([
    forgetVault(SLOTS[slot].vaultName),
    forgetValue(identityRecord(slot)),
  ]);

  return vault && identity;
}

/// Removes the key of `slot` from this browser. The passkey stays in the authenticator.
export async function forgetOwnerKey(slot: KeySlot = "current"): Promise<boolean> {
  const physical = await physicalSlot(slot);
  const forgotten = await forgetSlot(physical);
  if (slot === "current") await forgetValue(ACTIVE_SLOT_RECORD);

  return forgotten;
}

/// Makes the `next` key the `current` one and removes the old current key from this browser. The
/// caller does it once the wallet has moved to the new key.
export async function promoteNextKey(): Promise<void> {
  const old = await physicalSlot("current");
  const next = await physicalSlot("next");

  await forgetValue(ACTIVE_SLOT_RECORD);
  if ((await keepValue(ACTIVE_SLOT_RECORD, next)) !== "kept")
    throw new Error("This browser cannot keep the new owner key as the current one.");

  await forgetSlot(old);
}
