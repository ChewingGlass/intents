// The vault's balances on devnet: SOL, and every token account under both token programs.

import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { dataView, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { LAMPORTS_PER_SOL, lamports, multipleAccounts, rpc } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";
import {
  type MintableToken,
  SOL_MINT,
  TOKEN_2022_PROGRAM,
  TOKEN_METADATA_PROGRAM,
  TOKEN_PROGRAM,
  TOKENS,
} from "@/tokens";

const TOKEN_PROGRAMS = [TOKEN_PROGRAM, TOKEN_2022_PROGRAM];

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
        owner: z.string(),
        data: z.object({
          parsed: z
            .object({
              info: z.object({
                mintAuthority: z.nullable(z.string()).optional(),
                extensions: z.array(Metadata).optional(),
              }),
            })
            .optional(),
        }),
      })
    )
  ),
});

/// What the page reads from a set of mints in one call, and one more for classic mints' metadata.
export interface MintFacts {
  /** The name and symbol of each mint with metadata. A mint with none is left out. */
  names: Map<string, MintName>;
  /** The mints whose mint authority is `owner`, so `owner` can mint more of them. */
  mintable: MintableToken[];
}

/// A Token-2022 mint names itself in its metadata extension. A classic mint names itself in its
/// Metaplex Token Metadata account.
export async function mintFacts(mints: string[], owner: string): Promise<MintFacts> {
  if (mints.length === 0) return { names: new Map(), mintable: [] };

  const { value } = await rpc(
    "getMultipleAccounts",
    [mints, { encoding: "jsonParsed" }],
    ParsedMints
  );
  const extensionNames = mints.flatMap((mint, index) => {
    const extensions = value[index]?.data.parsed?.info.extensions ?? [];
    const metadata = extensions.find((extension) => extension.extension === "tokenMetadata")?.state;

    return metadata?.name && metadata.symbol
      ? [[mint, { name: metadata.name, symbol: metadata.symbol }] as const]
      : [];
  });
  const named = new Set(extensionNames.map(([mint]) => mint));
  const classic = mints.filter(
    (mint, index) => value[index]?.owner === TOKEN_PROGRAM && !named.has(mint)
  );

  return {
    names: new Map([...extensionNames, ...(await metaplexNames(classic))]),
    mintable: mints.flatMap((mint, index) => {
      const account = value[index];
      return account?.data.parsed?.info.mintAuthority === owner
        ? [{ mint, program: account.owner }]
        : [];
    }),
  };
}

const METADATA_SEED = utf8("metadata");
/// The key byte, the update authority and the mint come before the name.
const METADATA_NAME_OFFSET = 65;

/// The name and symbol in each classic mint's Token Metadata account. Token Metadata pads them with
/// zero bytes.
async function metaplexNames(mints: string[]): Promise<(readonly [string, MintName])[]> {
  if (mints.length === 0) return [];

  const program = fromBase58(TOKEN_METADATA_PROGRAM);
  const addresses = await Promise.all(
    mints.map((mint) =>
      programAddress(TOKEN_METADATA_PROGRAM, [METADATA_SEED, program, fromBase58(mint)])
    )
  );
  const accounts = await multipleAccounts(addresses);

  return mints.flatMap((mint, index) => {
    const account = accounts[index];
    if (account === null || account === undefined || account.owner !== TOKEN_METADATA_PROGRAM)
      return [];

    const data = fromBase64(account.data[0]);
    const name = borshString(data, METADATA_NAME_OFFSET);
    const symbol = name === null ? null : borshString(data, name.end);

    return name !== null && symbol !== null && name.text !== "" && symbol.text !== ""
      ? [[mint, { name: name.text, symbol: symbol.text }] as const]
      : [];
  });
}

/// A borsh string at `offset` without its padding, and the offset after it.
function borshString(data: Uint8Array, offset: number): { text: string; end: number } | null {
  if (data.length < offset + 4) return null;

  const length = dataView(data).getUint32(offset, true);
  const end = offset + 4 + length;
  if (data.length < end) return null;

  const text = new TextDecoder().decode(data.subarray(offset + 4, end)).replace(/\0+$/, "");

  return { text, end };
}

const ParsedMint = z.object({
  value: z.nullable(
    z.object({ data: z.object({ parsed: z.object({ info: z.object({ decimals: z.number() }) }) }) })
  ),
});

/// A mint's decimals as the chain holds them. SOL's mint is the System program, at 9.
export async function mintDecimals(mint: string): Promise<number> {
  if (mint === SOL_MINT) return TOKENS.SOL.decimals;

  const { value } = await rpc("getAccountInfo", [mint, { encoding: "jsonParsed" }], ParsedMint);
  if (value === null)
    return fail({ kind: "notOnDevnet", reason: `${mint} is not a mint on devnet` });

  return value.data.parsed.info.decimals;
}
