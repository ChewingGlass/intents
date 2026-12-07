// A key for a new account that must sign its own creation, such as a coin's mint or a collectible.
// The page makes it for one request. Its private key cannot be exported, and the page drops it
// after the request lands.

import { base58 } from "@sdp/intents-client/encoding";

import type { NewKey } from "@sdp/intents-command/fill/service";

/// An Ed25519 key pair whose private key cannot be exported.
export function generateKeyPair(): Promise<CryptoKeyPair> {
  return crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
}

/// The address of `keys` and a signer with its private key.
async function keySigner(keys: CryptoKeyPair): Promise<NewKey> {
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

  const address = base58(publicKey);
  let commitment: string | null = null;

  return {
    address,
    sign: async (transaction) => {
      if (!transaction.coSigners.includes(address))
        throw new Error(`The reviewed transaction requires no signature from ${address}.`);

      if (commitment !== null && commitment !== transaction.commitment)
        throw new Error(`The generated key of ${address} belongs to another reviewed operation.`);

      commitment = transaction.commitment;
      return new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(transaction.message()))
      );
    },
  };
}

export async function newKey(): Promise<NewKey> {
  return keySigner(await generateKeyPair());
}
