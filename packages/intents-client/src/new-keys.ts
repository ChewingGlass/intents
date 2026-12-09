// Keys that the page generated for a new account that must sign, such as the mint of a launch or the
// asset of a mint. A bunker's vault signs by seeds, so the caller co-signs for such an account. The
// page holds each key in memory with a private key that it cannot export, and a reload forgets it.

import type { ApprovedRelayTransaction } from "@sdp/intents-verifier";
import { base58 } from "#/encoding";

interface GeneratedKey {
  privateKey: CryptoKey;
  commitment: string | null;
}

const generated = new Map<string, GeneratedKey>();

/// A new key, whose address the page puts in a signer input.
export async function generateNewKey(): Promise<string> {
  const keys = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
  const address = base58(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));
  generated.set(address, { privateKey: keys.privateKey, commitment: null });

  return address;
}

export async function newKeySignatures(
  transaction: ApprovedRelayTransaction,
  requestedKeys: readonly string[]
): Promise<{ address: string; signature: string }[]> {
  const commitment = transaction.commitment;
  if (commitment === null) throw new Error("a generated key signs only a reviewed execute");

  const keys = transaction.coSigners.map((address) => {
    const key = generated.get(address);
    if (key === undefined || !requestedKeys.includes(address))
      throw new Error(`the request has no generated key of ${address}`);

    if (key.commitment !== null && key.commitment !== commitment)
      throw new Error(`the generated key of ${address} belongs to another reviewed operation`);

    return { address, key };
  });
  const message = transaction.message();
  for (const { key } of keys) {
    key.commitment = commitment;
  }

  return Promise.all(
    keys.map(async ({ address, key }) => {
      const signature = new Uint8Array(
        await crypto.subtle.sign("Ed25519", key.privateKey, Uint8Array.from(message))
      );

      return { address, signature: base58(signature) };
    })
  );
}
