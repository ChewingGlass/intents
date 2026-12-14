// A key for a new account that must sign its own creation, such as a coin's mint or a collectible.
// The page makes it for one request. Its private key cannot be exported, and it signs only the
// transaction that the page approved for the owner's reviewed text.

import { GeneratedKey } from "@sdp/intents-client/new-keys";

import type { NewKey } from "@sdp/intents-command/fill/service";

/// An Ed25519 key pair whose private key cannot be exported.
export function generateKeyPair(): Promise<CryptoKeyPair> {
  return crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
}

export function newKey(): Promise<NewKey> {
  return GeneratedKey.generate();
}
