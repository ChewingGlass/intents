// An address that the System program derives from a base, a seed and an owner, as
// `create_with_seed` does: the SHA-256 of the three.

import { base58, fromBase58 } from "@sdp/intents-client/encoding";

export async function addressWithSeed(base: string, seed: string, owner: string): Promise<string> {
  const input = Uint8Array.from([
    ...fromBase58(base),
    ...new TextEncoder().encode(seed),
    ...fromBase58(owner),
  ]);

  return base58(new Uint8Array(await crypto.subtle.digest("SHA-256", input)));
}
