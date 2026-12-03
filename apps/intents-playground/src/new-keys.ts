// Keys that the page generated for a new account that must sign, such as the mint of a launch or the
// asset of a mint. A bunker's vault signs by seeds, so the caller co-signs for such an account. The
// page holds each key in memory with a private key that it cannot export, and a reload forgets it.

import { signerAddresses } from "@/browser-wallet";
import { base58 } from "@/encoding";

const generated = new Map<string, CryptoKey>();

/// A new key, whose address the page puts in a signer input.
export async function generateNewKey(): Promise<string> {
  const keys = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
  const address = base58(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));
  generated.set(address, keys.privateKey);

  return address;
}

/// The owner's signature of the latest bunker text that the page signed. The local wallet sends a
/// relay with a new key's signature only when it runs this text.
export interface BunkerText {
  owner: string;
  signature: string;
}

let approvedText: BunkerText | null = null;

export function approveText(text: BunkerText): void {
  approvedText = text;
}

export function latestApprovedText(): BunkerText | null {
  return approvedText;
}

/// The signatures of the generated keys that the message itself requires. The page reads the
/// signers from the message, never from a service's list, so a service cannot choose what a key
/// signs for. The page sends these only to the local wallet, which also checks the bunker text.
export async function newKeySignatures(
  message: Uint8Array
): Promise<{ address: string; signature: string }[]> {
  const required = signerAddresses(message).filter((address) => generated.has(address));

  return Promise.all(
    required.map(async (address) => {
      const key = generated.get(address);
      if (key === undefined) throw new Error(`the page holds no key of ${address}`);
      const signature = new Uint8Array(
        await crypto.subtle.sign("Ed25519", key, Uint8Array.from(message))
      );

      return { address, signature: base58(signature) };
    })
  );
}
