// The calls of an owner rotation. Each one waits for an API that the core or admin milestone has
// not published, and fails with `NotWiredError` until the wiring replaces it.

import type { Mnemonic } from "@sdp/owner-keys/mnemonic";

import { NotWiredError } from "@/devnet/not-wired";
import type { VaultFailure } from "@/devnet/passkey-vault/failure";
import type { SubmittedRevocation } from "@/devnet/revocation";
import type { Session } from "@/devnet/session";
import type { OwnerKeyEnrolled } from "@/onboarding/owner-key";

/// Enrolls the key of `mnemonic` as the new owner. It must keep the key that signs for the bunker
/// today, so it cannot use the vault slot of the current owner key.
export async function enrollNewOwnerKey(
  _mnemonic: Mnemonic
): Promise<OwnerKeyEnrolled | VaultFailure> {
  throw new NotWiredError("Enrolling a second owner key");
}

/// Asks the new key to sign a message. The new owner must prove that it can sign before the bunker
/// moves to it.
export async function signRotationTestMessage(_newOwner: OwnerKeyEnrolled): Promise<void> {
  throw new NotWiredError("The test signature of the new key");
}

/// Signs and submits the `set_owner` intent that moves the bunker to `newOwner`.
export async function submitSetOwner(
  _session: Session,
  _newOwner: OwnerKeyEnrolled
): Promise<SubmittedRevocation> {
  throw new NotWiredError("The set owner intent");
}
