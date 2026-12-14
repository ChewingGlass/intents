// A passkey vault wraps one secret, such as a signing seed, under a secret from the WebAuthn PRF
// extension. The vault stores the credential id, the PRF salt, the IV and the ciphertext. The
// authenticator keeps the PRF secret, so a copy of the browser profile holds only ciphertext.
// Each unlock is one passkey prompt, and the caller erases the secret that it returns.

import type { Bytes } from "@/devnet/bytes";
import { forgetValue, keepValue, keptValue } from "@/devnet/kept-keys";
import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import {
  parseRecord,
  RECORD_VERSION,
  SALT_LENGTH,
  type VaultRecord,
} from "@/devnet/passkey-vault/record";
import {
  type CreatedPasskey,
  createPasskey,
  evaluatePrf,
  type PrfOutput,
} from "@/devnet/passkey-vault/webauthn";
import { open, seal } from "@/devnet/passkey-vault/wrap";

const RECORD_NAME_PREFIX = "passkey-vault:";
const PASSKEY_LABEL = "Bunker owner key";

export type VaultState =
  | { kind: "empty" }
  | { kind: "enrolled"; credentialId: Uint8Array }
  | { kind: "corrupt" }
  | { kind: "unavailable" };

export type Enrolled = { kind: "enrolled"; credentialId: Uint8Array; sync: PasskeySync };
export type Unlocked = { kind: "unlocked"; secret: Uint8Array };

type NewPasskeyPrf = { kind: "evaluated"; prfOutput: PrfOutput } | VaultFailure;

const recordName = (name: string) => `${RECORD_NAME_PREFIX}${name}`;

function sameBytes(left: Uint8Array, right: Uint8Array): boolean {
  return left.length === right.length && left.every((byte, index) => byte === right[index]);
}

/// Zeroes `bytes`. A caller erases the secret that `unlock` returns as soon as it has used it.
export function erase(bytes: Uint8Array): void {
  bytes.fill(0);
}

export async function vaultState(name: string): Promise<VaultState> {
  const stored = await keptValue(recordName(name));
  if (stored.kind === "missing") return { kind: "empty" };
  if (stored.kind === "unavailable") return { kind: "unavailable" };

  const record = parseRecord(stored.value);
  return record === null
    ? { kind: "corrupt" }
    : { kind: "enrolled", credentialId: record.credentialId };
}

/// Removes the stored record. The passkey stays in the authenticator, and the person deletes it there.
export function forgetVault(name: string): Promise<boolean> {
  return forgetValue(recordName(name));
}

/// The PRF output of the new passkey. Some authenticators evaluate it only on a later `get`.
async function prfOfNewPasskey(created: CreatedPasskey, salt: Bytes): Promise<NewPasskeyPrf> {
  if (!created.prfEnabled) return { kind: "prf-unsupported" };
  if (created.prfOutput !== null) return { kind: "evaluated", prfOutput: created.prfOutput };

  const evaluated = await evaluatePrf(created.credentialId, salt);
  if (evaluated.kind !== "evaluated") return evaluated;

  if (sameBytes(evaluated.credentialId, created.credentialId)) return evaluated;

  erase(evaluated.prfOutput);
  return { kind: "wrong-passkey" };
}

/// Creates a passkey and stores `secret` wrapped under its PRF secret. The caller keeps `secret`.
/// An existing vault under `name` is never replaced.
export async function enroll(name: string, secret: Uint8Array): Promise<Enrolled | VaultFailure> {
  if (secret.length === 0) return { kind: "empty-secret" };

  const state = await vaultState(name);
  if (state.kind === "enrolled") return { kind: "already-enrolled" };
  if (state.kind === "corrupt") return { kind: "corrupt-record" };
  if (state.kind === "unavailable") return { kind: "storage-unavailable" };

  const salt = crypto.getRandomValues(new Uint8Array(SALT_LENGTH));
  const created = await createPasskey(salt, PASSKEY_LABEL);
  if (created.kind !== "created") return created;

  const prf = await prfOfNewPasskey(created, salt);
  if (prf.kind !== "evaluated") return prf;

  const sealed = await seal(prf.prfOutput, created.credentialId, secret);
  erase(prf.prfOutput);

  const record: VaultRecord = {
    version: RECORD_VERSION,
    credentialId: created.credentialId,
    salt,
    ...sealed,
  };
  const outcome = await keepValue(recordName(name), record);
  if (outcome === "exists") return { kind: "already-enrolled" };
  if (outcome === "unavailable") return { kind: "storage-unavailable" };

  return { kind: "enrolled", credentialId: created.credentialId, sync: created.sync };
}

/// Asks for the passkey and returns the secret. The caller must `erase` it after use.
export async function unlock(name: string): Promise<Unlocked | VaultFailure> {
  const stored = await keptValue(recordName(name));
  if (stored.kind === "missing") return { kind: "not-enrolled" };
  if (stored.kind === "unavailable") return { kind: "storage-unavailable" };

  const record = parseRecord(stored.value);
  if (record === null) return { kind: "corrupt-record" };

  const evaluated = await evaluatePrf(record.credentialId, record.salt);
  if (evaluated.kind !== "evaluated") return evaluated;

  if (!sameBytes(evaluated.credentialId, record.credentialId)) {
    erase(evaluated.prfOutput);
    return { kind: "wrong-passkey" };
  }

  const secret = await open(evaluated.prfOutput, record.credentialId, record);
  erase(evaluated.prfOutput);

  return secret === null ? { kind: "decryption-failed" } : { kind: "unlocked", secret };
}
