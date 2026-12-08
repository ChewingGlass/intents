// The only value the vault stores. The PRF secret and the wrapping key never leave memory.

import { type Bytes, dataView } from "@/devnet/bytes";
import { field } from "@/devnet/passkey-vault/untrusted";

export const RECORD_VERSION = 1;
export const SALT_LENGTH = 32;
export const IV_LENGTH = 12;
export const AES_GCM_TAG_LENGTH = 16;

export type VaultRecord = {
  version: typeof RECORD_VERSION;
  credentialId: Bytes;
  salt: Bytes;
  iv: Bytes;
  ciphertext: Bytes;
};

function bytes(value: unknown, minLength: number, maxLength: number): Bytes | null {
  return value instanceof Uint8Array && value.length >= minLength && value.length <= maxLength
    ? Uint8Array.from(value)
    : null;
}

/// Parses a stored value. Any value that is not a version 1 record gives `null`.
export function parseRecord(value: unknown): VaultRecord | null {
  const credentialId = bytes(field(value, "credentialId"), 1, 1023);
  const salt = bytes(field(value, "salt"), SALT_LENGTH, SALT_LENGTH);
  const iv = bytes(field(value, "iv"), IV_LENGTH, IV_LENGTH);
  const ciphertext = bytes(field(value, "ciphertext"), AES_GCM_TAG_LENGTH + 1, 4096);

  if (
    field(value, "version") !== RECORD_VERSION ||
    credentialId === null ||
    salt === null ||
    iv === null ||
    ciphertext === null
  )
    return null;

  return { version: RECORD_VERSION, credentialId, salt, iv, ciphertext };
}

/// The associated data of the ciphertext: the version byte, then the credential id.
export function associatedData(version: number, credentialId: Uint8Array): Bytes {
  const data = new Uint8Array(1 + credentialId.length);
  dataView(data).setUint8(0, version);
  data.set(credentialId, 1);

  return data;
}
