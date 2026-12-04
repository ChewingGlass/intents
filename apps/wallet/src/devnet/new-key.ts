// A key for a new account that must sign its own creation, such as a coin's mint or a collectible.
// The page makes it for one request. Its private key cannot be exported, and the page drops it
// after the request lands. The fee payer's kept key signs through the same signer.

import { base58 } from "@sdp/intents-client/encoding";

import type { NewKey } from "@/devnet/send";

/// An Ed25519 key pair whose private key cannot be exported.
export function generateKeyPair(): Promise<CryptoKeyPair> {
  return crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
}

/// The address of `keys` and a signer with its private key.
export async function keySigner(keys: CryptoKeyPair): Promise<NewKey> {
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

  return {
    address: base58(publicKey),
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}

export async function newKey(): Promise<NewKey> {
  return keySigner(await generateKeyPair());
}
