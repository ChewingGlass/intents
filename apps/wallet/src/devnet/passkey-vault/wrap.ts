// AES-GCM wrapping under a key that HKDF derives from the passkey's PRF secret.

import { type Bytes, utf8 } from "@/devnet/bytes";
import { associatedData, IV_LENGTH, RECORD_VERSION } from "@/devnet/passkey-vault/record";

/// The length of a PRF output. WebAuthn hashes the salt to 32 bytes and the HMAC gives 32 bytes.
export const PRF_OUTPUT_LENGTH = 32;

const HKDF_INFO = Uint8Array.from(utf8("sdp-intents/passkey-vault/v1/aes-gcm-256"));

async function wrappingKey(prfOutput: Bytes): Promise<CryptoKey> {
  const material = await crypto.subtle.importKey("raw", prfOutput, "HKDF", false, ["deriveKey"]);

  return crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: HKDF_INFO },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"]
  );
}

export type Sealed = { iv: Bytes; ciphertext: Bytes };

export async function seal(
  prfOutput: Bytes,
  credentialId: Uint8Array,
  secret: Uint8Array
): Promise<Sealed> {
  const iv = crypto.getRandomValues(new Uint8Array(IV_LENGTH));
  const additionalData = associatedData(RECORD_VERSION, credentialId);
  const plaintext = Uint8Array.from(secret);
  try {
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv, additionalData },
      await wrappingKey(prfOutput),
      plaintext
    );

    return { iv, ciphertext: new Uint8Array(ciphertext) };
  } finally {
    plaintext.fill(0);
  }
}

/// Returns `null` when the ciphertext, its associated data or the PRF output is not the sealed one.
export async function open(
  prfOutput: Bytes,
  credentialId: Uint8Array,
  sealed: Sealed
): Promise<Bytes | null> {
  const additionalData = associatedData(RECORD_VERSION, credentialId);
  try {
    const secret = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv: sealed.iv, additionalData },
      await wrappingKey(prfOutput),
      sealed.ciphertext
    );
    return new Uint8Array(secret);
  } catch {
    return null;
  }
}
