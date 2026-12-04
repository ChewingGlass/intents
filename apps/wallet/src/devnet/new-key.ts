// A key for a new account that must sign its own creation, such as a coin's mint or a collectible.
// The page makes it for one request. Its private key cannot be exported, and the page drops it
// after the request lands.

import { base58 } from "@sdp/intents-client/encoding";

import type { NewKey } from "@/devnet/send";

export async function newKey(): Promise<NewKey> {
  const keys = (await crypto.subtle.generateKey("Ed25519", false, [
    "sign",
    "verify",
  ])) as CryptoKeyPair;
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

  return {
    address: base58(publicKey),
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}
