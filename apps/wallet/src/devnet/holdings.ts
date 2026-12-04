// The vault's balances on devnet: SOL, and every token account under both token programs.

import { z } from "zod";

import { fail } from "@/devnet/errors";
import { LAMPORTS_PER_SOL, lamports, rpc } from "@/devnet/rpc";

const TOKEN_PROGRAMS = [
  // biome-ignore lint/security/noSecrets: a public program id.
  "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
  // biome-ignore lint/security/noSecrets: a public program id.
  "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
];

export interface TokenBalance {
  mint: string;
  amount: number;
  units: bigint;
  decimals: number;
}

export interface MintName {
  name: string;
  symbol: string;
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

export async function solBalance(owner: string): Promise<number> {
  return (await lamports(owner)) / LAMPORTS_PER_SOL;
}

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

const Metadata = z.object({
  extension: z.string(),
  state: z.object({ name: z.string().optional(), symbol: z.string().optional() }),
});
const ParsedMints = z.object({
  value: z.array(
    z.nullable(
      z.object({
        data: z.object({
          parsed: z
            .object({ info: z.object({ extensions: z.array(Metadata).optional() }) })
            .optional(),
        }),
      })
    )
  ),
});

/// The name and symbol that each Token-2022 mint's metadata extension holds. A mint with none is
/// left out.
export async function mintNames(mints: string[]): Promise<Map<string, MintName>> {
  if (mints.length === 0) return new Map();

  const { value } = await rpc(
    "getMultipleAccounts",
    [mints, { encoding: "jsonParsed" }],
    ParsedMints
  );
  const named = mints.flatMap((mint, index) => {
    const extensions = value[index]?.data.parsed?.info.extensions ?? [];
    const metadata = extensions.find((extension) => extension.extension === "tokenMetadata")?.state;

    return metadata?.name && metadata.symbol
      ? [[mint, { name: metadata.name, symbol: metadata.symbol }] as const]
      : [];
  });

  return new Map(named);
}

const ParsedMint = z.object({
  value: z.nullable(
    z.object({ data: z.object({ parsed: z.object({ info: z.object({ decimals: z.number() }) }) }) })
  ),
});

/// A mint's decimals as the chain holds them. SOL's mint is the System program, at 9.
export async function mintDecimals(mint: string): Promise<number> {
  if (mint === "11111111111111111111111111111111") return 9;

  const { value } = await rpc("getAccountInfo", [mint, { encoding: "jsonParsed" }], ParsedMint);
  if (value === null)
    return fail({ kind: "notOnDevnet", reason: `${mint} is not a mint on devnet` });

  return value.data.parsed.info.decimals;
}
