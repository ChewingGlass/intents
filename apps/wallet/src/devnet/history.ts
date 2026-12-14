// A wallet's landed transactions, newest first, as `GET /v1/wallets/{address}/history` reads them.

import { z } from "zod";

import { serviceGet } from "@/devnet/service-http";

/// One intent of a landed transaction. `message` is the text that the owner signed, rendered from
/// the chain as it is now. An intent that does not render holds `error`.
export interface HistoryIntent {
  interface?: string;
  implementation?: string;
  inputs?: Record<string, unknown>;
  message?: string;
  display?: string;
  signed?: boolean | null;
  error?: string;
  decodeError?: string;
}

const Transaction = z.object({
  signature: z.string(),
  slot: z.string(),
  blockTime: z.number().nullable(),
  status: z.enum(["succeeded", "failed"]),
  error: z.string().optional(),
  lamportsChange: z.string().nullable(),
  readError: z.string().optional(),
});

const Intent = z.object({
  interface: z.string().optional(),
  implementation: z.string().optional(),
  inputs: z.record(z.string(), z.unknown()).optional(),
  message: z.string().optional(),
  display: z.string().optional(),
  signed: z.boolean().nullable().optional(),
  error: z.string().optional(),
  decodeError: z.string().optional(),
});

const Entry = z.discriminatedUnion("kind", [
  Transaction.extend({ kind: z.literal("intents"), intents: z.array(Intent) }),
  Transaction.extend({ kind: z.literal("other") }),
]);

export type HistoryEntry = z.infer<typeof Entry>;

const WalletHistory = z.object({ transactions: z.array(Entry), next: z.string().nullable() });

export type WalletHistory = z.infer<typeof WalletHistory>;

/// `lists` are organization lists, such as `chewing.glass/assets`, whose labels the displays print.
export function walletHistory(
  wallet: string,
  before: string | null,
  limit: number,
  lists: readonly string[] = []
): Promise<WalletHistory> {
  const query = [
    `limit=${limit}`,
    ...(before === null ? [] : [`before=${before}`]),
    ...(lists.length === 0 ? [] : [`lists=${lists.map(encodeURIComponent).join(",")}`]),
  ].join("&");

  return serviceGet(`/v1/wallets/${wallet}/history?${query}`, WalletHistory);
}
