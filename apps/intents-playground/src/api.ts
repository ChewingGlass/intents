// The playground's routes. The dev server forwards `/api` to the intents service and `/wallet` to
// the local wallet, which holds the test keys.

import { toBase64 } from "@intents/client/encoding";
import { call, type Plan, post, serviceClient } from "@intents/client/service";
import type { ReviewedTransaction } from "@intents/verifier";
import { z } from "zod";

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
  /// The connected browser wallet's account.
  mine?: boolean;
}

const WALLET = "/wallet";

const RingBalanceSchema = z.object({
  name: z.string(),
  address: z.string(),
  lamports: z.number(),
  tokens: z.record(z.string(), z.string()),
}) satisfies z.ZodType<RingBalance>;

const WalletSchema = z.object({
  name: z.string(),
  address: z.string(),
  mine: z.boolean().exactOptional(),
}) satisfies z.ZodType<Wallet>;

export const api = {
  ...serviceClient("/api"),
  wallets: () =>
    call(WALLET, "/wallets", z.object({ wallets: z.array(WalletSchema) })).then(
      (body) => body.wallets
    ),
  /// The wallet builds the spend that a `build` names, and proves it with its own prover or the
  /// service's. Only the caller talks to its wallet.
  build: (spend: Record<string, unknown>, prover: Prover) =>
    post(WALLET, "/shielded/build", { spend, prover }, z.record(z.string(), z.unknown())),
  send: (
    transaction: ReviewedTransaction,
    presigned: NonNullable<Plan["transaction"]>["presigned"] = []
  ) =>
    post(
      WALLET,
      "/send",
      {
        message: toBase64(transaction.message()),
        presigned,
        intents: transaction.known,
        allowedSigners: transaction.signers,
        ...(transaction.book === null ? {} : { labels: transaction.book }),
      },
      z.object({ signature: z.string(), override: z.string().exactOptional() })
    ),
  ring: () =>
    call(WALLET, "/ring", z.object({ wallets: z.array(RingBalanceSchema) })).then(
      (body) => body.wallets
    ),
  shield: (address: string, lamports: number) =>
    post(WALLET, "/ring/shield", { address, lamports }, z.object({ lamports: z.number() })),
  /// The Jupiter wrapper's switch that adds an approval to an attacker.
  adapterMode: (malicious: boolean) =>
    fetch("/adapter/mode", { method: "POST", body: JSON.stringify({ malicious }) }).then(
      (response) => response.ok
    ),
};
