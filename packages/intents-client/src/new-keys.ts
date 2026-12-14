// Keys that the page generates for a new account that must sign, such as the mint of a launch or the
// asset of a mint. A Vector wallet signs by seeds, so the page co-signs for such an account. The page
// holds each key in memory with a private key that it cannot export, and a reload forgets it.

import type { ApprovedRelayTransaction } from "@sdp/intents-verifier";

import { base58 } from "#/encoding";

/// A generated key. It signs only an approved transaction that needs it, and only the transaction
/// of one reviewed operation: the first commitment that it signs binds it.
export class GeneratedKey {
  readonly address: string;
  readonly #privateKey: CryptoKey;
  #commitment: string | null = null;

  private constructor(address: string, privateKey: CryptoKey) {
    this.address = address;
    this.#privateKey = privateKey;
  }

  static async generate(): Promise<GeneratedKey> {
    const keys = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
    const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey));

    return new GeneratedKey(base58(publicKey), keys.privateKey);
  }

  async sign(transaction: ApprovedRelayTransaction): Promise<Uint8Array> {
    if (!transaction.coSigners.includes(this.address))
      throw new Error(`the approved transaction needs no signature from ${this.address}`);

    if (this.#commitment !== null && this.#commitment !== transaction.commitment)
      throw new Error(`the generated key of ${this.address} belongs to another reviewed operation`);

    this.#commitment = transaction.commitment;
    const signature = await crypto.subtle.sign("Ed25519", this.#privateKey, transaction.message());

    return new Uint8Array(signature);
  }
}
