// `@sdp/intents-verifier` in the browser. The page derives the bunker's addresses itself, so a
// service cannot have the wallet show another vault as the owner's.

import { Verifier } from "@sdp/intents-verifier";

let loading: Promise<Verifier> | null = null;

function verifier(): Promise<Verifier> {
  loading ??= import("@sdp/intents-verifier/verifier.wasm?url")
    .then((module) => Verifier.load(module.default))
    .catch((error: unknown) => {
      loading = null;
      throw error;
    });

  return loading;
}

/// The bunker and the vault of `owner`, as the bunker program derives them.
export async function bunkerAddresses(owner: string): Promise<{ bunker: string; vault: string }> {
  return (await verifier()).bunker(owner);
}

/// The program address of `seeds` under `program`, derived in the page.
export async function programAddress(
  program: string,
  seeds: readonly Uint8Array[]
): Promise<string> {
  return (await verifier()).programAddress(program, seeds);
}
