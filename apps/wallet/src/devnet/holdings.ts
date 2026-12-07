// An owner's token balances on devnet: every token account under the two token programs that the
// spec knows. `devnet/token-names.ts` names the mints.

import { fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { fail } from "@/devnet/errors";
import { accountInfo, rpc } from "@/devnet/rpc";
import { SOL, TOKEN_2022_PROGRAM, TOKEN_PROGRAM } from "@/tokens";

const TOKEN_PROGRAMS = [TOKEN_PROGRAM, TOKEN_2022_PROGRAM];

export interface TokenBalance {
  mint: string;
  amount: number;
  units: bigint;
  decimals: number;
}

const TokenAccounts = z.object({
  value: z.array(
    z.object({
      account: z.object({
        data: z.object({
          parsed: z.object({
            info: z.object({
              mint: z.string(),
              tokenAmount: z.object({
                amount: z.string().regex(/^\d+$/),
                uiAmount: z.nullable(z.number()),
                decimals: z.number(),
              }),
            }),
          }),
        }),
      }),
    })
  ),
});

/// Each mint's total over the owner's accounts. An empty account counts for nothing.
export async function tokenBalances(owner: string): Promise<TokenBalance[]> {
  const lists = await Promise.all(
    TOKEN_PROGRAMS.map((programId) =>
      rpc(
        "getTokenAccountsByOwner",
        [owner, { programId }, { encoding: "jsonParsed", commitment: "confirmed" }],
        TokenAccounts
      )
    )
  );
  const totals = new Map<string, TokenBalance>();

  for (const { account } of lists.flatMap((list) => list.value)) {
    const { mint, tokenAmount } = account.data.parsed.info;
    const amount = tokenAmount.uiAmount ?? 0;
    const known = totals.get(mint);

    totals.set(mint, {
      mint,
      decimals: tokenAmount.decimals,
      amount: (known?.amount ?? 0) + amount,
      units: (known?.units ?? 0n) + BigInt(tokenAmount.amount),
    });
  }

  return [...totals.values()].filter((balance) => balance.amount > 0);
}

export async function mintDecimals(mint: string): Promise<number> {
  if (mint === SOL.mint) return SOL.decimals;

  const found = await accountInfo(mint);
  if (found !== null && TOKEN_PROGRAMS.includes(found.owner) && found.data[1] === "base64") {
    const bytes = fromBase64(found.data[0]);
    const ordinary = bytes.length === 82;
    const extended =
      found.owner === TOKEN_2022_PROGRAM &&
      bytes.length > 165 &&
      bytes.length !== 355 &&
      bytes[165] === 1;
    const decimals = bytes[44];
    if ((ordinary || extended) && bytes[45] === 1 && decimals !== undefined) return decimals;
  }

  return fail({ kind: "wallet", reason: "The amount's mint is invalid." });
}
