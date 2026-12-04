// The vault's balances on devnet: SOL, and every token account under both token programs.

import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import type { Collectible } from "@/data";
import { dataView, utf8 } from "@/devnet/bytes";
import { isMasterEdition } from "@/devnet/collectibles";
import { fail } from "@/devnet/errors";
import { LAMPORTS_PER_SOL, lamports, multipleAccounts, type RawAccount, rpc } from "@/devnet/rpc";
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
                decimals: z.number().optional(),
                supply: z.string().optional(),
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
  /** The Token Metadata NFTs among the mints. They are collectibles, not holdings. */
  nfts: Collectible[];
}

/// A Token-2022 mint names itself in its metadata extension. A classic mint names itself in its
/// Metaplex Token Metadata account.
export async function mintFacts(mints: string[], owner: string): Promise<MintFacts> {
  if (mints.length === 0) return { names: new Map(), mintable: [], nfts: [] };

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
  const singles = classic.filter((mint) => {
    const info = value[mints.indexOf(mint)]?.data.parsed?.info;
    return info?.decimals === 0 && info.supply === "1";
  });
  const metaplex = await tokenMetadataFacts(classic, singles);

  return {
    names: new Map([...extensionNames, ...metaplex.names]),
    nfts: metaplex.nfts,
    mintable: mints.flatMap((mint, index) => {
      const account = value[index];
      return account?.data.parsed?.info.mintAuthority === owner
        ? [{ mint, program: account.owner }]
        : [];
    }),
  };
}

const METADATA_SEED = utf8("metadata");
const EDITION_SEED = utf8("edition");
/// The key byte, the update authority and the mint come before the name.
const METADATA_NAME_OFFSET = 65;

interface TokenMetadataFacts {
  names: (readonly [string, MintName])[];
  nfts: Collectible[];
}

/// The Token Metadata account of each classic mint, and the master edition of each mint in
/// `singles`, in one read. A single token with a master edition is an NFT, so it gets no name.
async function tokenMetadataFacts(
  classic: string[],
  singles: string[]
): Promise<TokenMetadataFacts> {
  if (classic.length === 0) return { names: [], nfts: [] };

  const program = fromBase58(TOKEN_METADATA_PROGRAM);
  const pda = (mint: string, ...rest: Uint8Array[]) =>
    programAddress(TOKEN_METADATA_PROGRAM, [METADATA_SEED, program, fromBase58(mint), ...rest]);
  const addresses = await Promise.all([
    ...classic.map((mint) => pda(mint)),
    ...singles.map((mint) => pda(mint, EDITION_SEED)),
  ]);
  const accounts = await multipleAccounts(addresses);
  const names = new Map(classic.map((mint, index) => [mint, metadataName(accounts[index])]));

  const nfts = singles.flatMap((mint, index) => {
    const name = names.get(mint);
    return name && isMasterEdition(accounts[classic.length + index])
      ? [{ name: name.name, asset: mint, standard: "tokenMetadata" as const }]
      : [];
  });
  const nftMints = new Set(nfts.map((nft) => nft.asset));

  return {
    names: classic.flatMap((mint) => {
      const name = names.get(mint);
      return name && name.symbol !== "" && !nftMints.has(mint) ? [[mint, name] as const] : [];
    }),
    nfts,
  };
}

/// The name and symbol in a Token Metadata account, which pads them with zero bytes.
function metadataName(account: RawAccount | null | undefined): MintName | null {
  if (account === null || account === undefined || account.owner !== TOKEN_METADATA_PROGRAM)
    return null;

  const data = fromBase64(account.data[0]);
  const name = borshString(data, METADATA_NAME_OFFSET);
  const symbol = name === null ? null : borshString(data, name.end);

  return name !== null && symbol !== null && name.text !== ""
    ? { name: name.text, symbol: symbol.text }
    : null;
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
