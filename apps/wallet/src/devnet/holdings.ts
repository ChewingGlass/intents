// The vault's balances on devnet: SOL, and every token account under both token programs.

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
  decimals: number;
}

export interface MintName {
  name: string;
  symbol: string;
}

interface ParsedTokenAccount {
  account: {
    data: {
      parsed: {
        info: { mint: string; tokenAmount: { uiAmount: number | null; decimals: number } };
      };
    };
  };
}

export async function solBalance(owner: string): Promise<number> {
  return (await lamports(owner)) / LAMPORTS_PER_SOL;
}

/// Each mint's total over the owner's accounts. An empty account counts for nothing.
export async function tokenBalances(owner: string): Promise<TokenBalance[]> {
  const lists = await Promise.all(
    TOKEN_PROGRAMS.map((programId) =>
      rpc<{ value: ParsedTokenAccount[] }>("getTokenAccountsByOwner", [
        owner,
        { programId },
        { encoding: "jsonParsed", commitment: "confirmed" },
      ])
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
    });
  }

  return [...totals.values()].filter((balance) => balance.amount > 0);
}

interface ParsedMint {
  data: {
    parsed?: {
      info: { extensions?: { extension: string; state: { name?: string; symbol?: string } }[] };
    };
  };
}

/// The name and symbol that each Token-2022 mint's metadata extension holds. A mint with none is
/// left out.
export async function mintNames(mints: string[]): Promise<Map<string, MintName>> {
  if (mints.length === 0) return new Map();

  const { value } = await rpc<{ value: (ParsedMint | null)[] }>("getMultipleAccounts", [
    mints,
    { encoding: "jsonParsed" },
  ]);
  const named = mints.flatMap((mint, index) => {
    const extensions = value[index]?.data.parsed?.info.extensions ?? [];
    const metadata = extensions.find((extension) => extension.extension === "tokenMetadata")?.state;

    return metadata?.name && metadata.symbol
      ? [[mint, { name: metadata.name, symbol: metadata.symbol }] as const]
      : [];
  });

  return new Map(named);
}
