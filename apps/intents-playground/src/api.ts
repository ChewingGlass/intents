// The playground's routes. The dev server forwards `/api` to the intents service and `/wallet` to
// the local wallet, which holds the test keys.

import type { BunkerText } from "@sdp/intents-client/new-keys";
import { call, type Plan, post, serviceClient } from "@sdp/intents-client/service";

/// Where a build proves its spend. The service's prover sees the spend; it cannot sign it.
export type Prover = "wallet" | "service";

/// A local wallet's private balances, from its unspent notes in the privacy ring: SOL in lamports,
/// and each SPL asset's base units by mint.
export interface RingBalance {
  name: string;
  address: string;
  lamports: number;
  tokens: Record<string, string>;
}

/// A wallet that the local wallet holds, with its name.
export interface Wallet {
  name: string;
  address: string;
  /// The connected browser wallet's account, or its bunker's vault in bunker mode.
  mine?: boolean;
}

const WALLET = "/wallet";

export const api = {
  ...serviceClient("/api"),
  wallets: () => call<{ wallets: Wallet[] }>(WALLET, "/wallets").then((body) => body.wallets),
  /// The wallet builds the spend that a `build` names, and proves it with its own prover or the
  /// service's. Only the caller talks to its wallet.
  build: (spend: Record<string, unknown>, prover: Prover) =>
    post<Record<string, unknown>>(WALLET, "/shielded/build", { spend, prover }),
  /// `unverified` lists the instructions in no segment that the caller accepts. The wallet refuses
  /// the transaction unless the list equals what its own verification finds. Such an instruction
  /// may name a key of the wallet as a signer only under the development override
  /// `unverifiedSigners`, which the playground states when the person accepts unverified
  /// instructions, and which the wallet's answer names.
  /// `bunkerText` is the owner's signature of the text that a co-signed relay must run.
  send: (
    transaction: NonNullable<Plan["transaction"]>,
    unverified: number[],
    intents: string[] = [],
    bunkerText: BunkerText | null = null
  ) =>
    post<{ signature: string; override?: string }>(WALLET, "/send", {
      message: transaction.messageBytes,
      presigned: transaction.presigned,
      unverified,
      unverifiedSigners: unverified.length > 0,
      intents,
      ...(bunkerText === null ? {} : { bunkerText }),
    }),
  ring: () => call<{ wallets: RingBalance[] }>(WALLET, "/ring").then((body) => body.wallets),
  shield: (address: string, lamports: number) =>
    post<{ lamports: number }>(WALLET, "/ring/shield", { address, lamports }),
  /// The Jupiter wrapper's switch that adds an approval to an attacker.
  adapterMode: (malicious: boolean) =>
    fetch("/adapter/mode", { method: "POST", body: JSON.stringify({ malicious }) }).then(
      (response) => response.ok
    ),
};
