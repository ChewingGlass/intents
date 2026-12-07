// The playground's routes. The dev server forwards `/api` to the intents service and `/wallet` to
// the local wallet, which holds the test keys.

import { toBase64 } from "@sdp/intents-client/encoding";
import { call, type Plan, post, serviceClient } from "@sdp/intents-client/service";
import type { ApprovedRelayTransaction, ReviewedTransaction } from "@sdp/intents-verifier";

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
  send: (
    transaction: ReviewedTransaction | ApprovedRelayTransaction,
    presigned: NonNullable<Plan["transaction"]>["presigned"] = []
  ) =>
    post<{ signature: string; override?: string }>(WALLET, "/send", {
      message: toBase64(transaction.message()),
      presigned,
      ...("approval" in transaction
        ? { bunkerText: transaction.approval }
        : {
            intents: transaction.known,
            allowedSigners: transaction.signers,
            ...(transaction.book === null ? {} : { labels: transaction.book }),
          }),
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
