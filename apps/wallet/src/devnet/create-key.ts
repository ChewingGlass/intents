// The key that signs the `open` of one bunker. The bunker's address derives from its public key.
// The private key cannot be exported, and the page drops the key once the bunker is open.

import { base58 } from "@sdp/intents-client/encoding";

import { generateKeyPair } from "@/devnet/new-key";

export interface CreateKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

export async function newCreateKey(): Promise<CreateKey> {
  const keys = await generateKeyPair();
  const address = base58(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));

  return {
    address,
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}
