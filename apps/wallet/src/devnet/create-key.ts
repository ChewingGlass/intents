// The key that signs the `open` of one bunker. The bunker's address derives from its public key, and
// the key that signs can open the bunker for any owner. The page keeps the key in IndexedDB until
// the open lands, so a reload resumes the same open, and deletes it right after.

import { base58 } from "@sdp/intents-client/encoding";

import { forgetKeyPair, keepKeyPair } from "@/devnet/kept-keys";

export interface CreateKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

const recordOf = (owner: string) => `create-key:${owner}`;

async function createKeyOf(keys: CryptoKeyPair): Promise<CreateKey> {
  const address = base58(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));

  return {
    address,
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}

/// The create key that an earlier load stored for `owner`, or a new one that is stored now. A
/// browser that keeps no storage gets a key that a reload loses, so no deposit address may show
/// before the open lands.
export async function keptCreateKey(owner: string): Promise<CreateKey> {
  return createKeyOf((await keepKeyPair(recordOf(owner))).keys);
}

/// Deletes the stored create key of `owner`. The caller does it once the open has landed.
export function forgetCreateKey(owner: string): Promise<void> {
  return forgetKeyPair(recordOf(owner));
}
