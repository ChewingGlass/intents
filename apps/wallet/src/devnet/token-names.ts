// What the page calls a token: the name, symbol and metadata URI of the registry's `token.metadata`
// read, and the symbol that a chosen organization's list suggests. A list's label goes first,
// because a minter can name any token "USDC". No signed text prints either.

import { z } from "zod";

import type { Collectible } from "@/data";
import { keepValue, keptValue } from "@/devnet/kept";
import { applyingImplementation, offeredRead, runRead } from "@/devnet/reads";
import { implementationName } from "@/model/actions";
import { labelsOfKind, type Offered } from "@/model/offered";
import { mintColor, SOL, SOL_MINT, type TokenInfo } from "@/tokens";

/// A token's metadata changes rarely, so the page reads it again once a day.
const METADATA_TTL_MS = 24 * 60 * 60 * 1000;

const TokenMetadata = z.object({
  name: z.string(),
  symbol: z.string(),
  uri: z.string(),
  collectible: z.boolean(),
  /// The implementation that read it, such as `chewing.glass/token2022.metadata@^1`.
  source: z.string(),
});
type TokenMetadata = z.infer<typeof TokenMetadata>;

const NO_METADATA: TokenMetadata = {
  name: "",
  symbol: "",
  uri: "",
  collectible: false,
  source: "",
};

const keyOf = (mint: string) => `token-metadata:${mint}`;

/// The metadata of `mint`, or none when no implementation of the read applies to it. A failed read
/// is kept nowhere, so the next page load reads again.
async function readMetadata(offered: Offered, mint: string, payer: string): Promise<TokenMetadata> {
  const kept = keptValue(keyOf(mint), TokenMetadata);
  if (kept !== null) return kept;

  const read = offeredRead(offered, "token.metadata");
  if (read === null) return NO_METADATA;

  const inputs = { mint };
  const implementation = await applyingImplementation(read, inputs, payer);
  const metadata =
    implementation === null
      ? NO_METADATA
      : TokenMetadata.parse({
          ...(await runRead(read, implementation, inputs)),
          source: implementation,
        });
  keepValue(keyOf(mint), metadata, METADATA_TTL_MS);

  return metadata;
}

/// The names of a set of mints, for the holdings and the collectibles.
export interface TokenNames {
  info: (mint: string, decimals: number) => TokenInfo;
  /// The mints that are collectibles, such as a Token Metadata NFT. They are not holdings.
  collectibles: Collectible[];
}

/// `payer` is any address, because a read pays nothing.
export async function tokenNames(
  offered: Offered,
  mints: string[],
  payer: string
): Promise<TokenNames> {
  const read = await Promise.all(
    mints.map(
      async (mint) =>
        [mint, await readMetadata(offered, mint, payer).catch(() => NO_METADATA)] as const
    )
  );
  const metadata = new Map(read);
  const listed = labelsOfKind(offered, "mint");
  const taken = takenSymbols([...listed.values()], [...metadata.values()]);

  const collectibles = read.flatMap(([mint, found]) =>
    found.collectible
      ? [
          {
            name: found.name,
            asset: mint,
            source: sourceName(found.source, "token.metadata"),
            uri: found.uri,
          },
        ]
      : []
  );

  return {
    info: (mint, decimals) =>
      tokenInfo(mint, decimals, listed.get(mint), metadata.get(mint), taken),
    collectibles,
  };
}

/// The words of the implementation that read a collectible, such as "metaplex core".
export function sourceName(implementation: string, interfaceName: string): string {
  return implementationName(implementation, interfaceName);
}

/// The symbols that a list labels, and those that more than one token's metadata claims.
function takenSymbols(listed: string[], metadata: TokenMetadata[]): Set<string> {
  const claims = metadata.map((found) => found.symbol).filter((symbol) => symbol !== "");
  const repeated = claims.filter((symbol, at) => claims.indexOf(symbol) !== at);

  return new Set([...listed, ...repeated]);
}

/// A token's symbol is its list label, or its own unique symbol, or else its whole mint, because the
/// page picks a token by its symbol.
export function tokenInfo(
  mint: string,
  decimals: number,
  listLabel: string | undefined,
  metadata: TokenMetadata | undefined,
  taken: ReadonlySet<string>
): TokenInfo {
  if (mint === SOL_MINT) return SOL;

  const own = metadata?.symbol ?? "";
  const symbol = listLabel ?? (own !== "" && !taken.has(own) ? own : mint);

  return {
    mint,
    symbol,
    name: metadata?.name || listLabel || "Token",
    decimals,
    color: mintColor(mint),
    uri: metadata?.uri || undefined,
  };
}
