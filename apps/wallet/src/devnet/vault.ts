// The vault as the wallet shows it, read from devnet. A vault's share token is a position, and a
// Token Metadata NFT is a collectible. Neither is a holding.

import type { Collectible } from "@/data";

import { collectibleAt } from "@/devnet/collectibles";
import { createdAccounts } from "@/devnet/created";
import { type MintName, mintFacts, tokenBalances } from "@/devnet/holdings";
import { placesOf, valuePositions } from "@/devnet/position-reads";
import { LAMPORTS_PER_SOL, multipleAccounts } from "@/devnet/rpc";
import { readStakes } from "@/devnet/stakes";
import type { Offered } from "@/model/offered";
import type { StakePosition, Validator, ValuedPosition } from "@/positions";
import { type Holding, TOKENS, type TokenInfo, tokenOfMint } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: ValuedPosition[];
  stakes: StakePosition[];
  liquid: ValuedPosition[];
  collectibles: Collectible[];
}

/// A listed token, or a token by its own metadata. Its minter chose that symbol, and the page picks
/// a token by its symbol, so a symbol that a listed token or another holding also uses becomes the
/// whole mint address.
export function tokenInfo(
  mint: string,
  decimals: number,
  names: Map<string, MintName>,
  takenSymbols: ReadonlySet<string> = new Set()
): TokenInfo {
  const named = names.get(mint);
  const symbol = named?.symbol;
  const unique = symbol !== undefined && symbol !== "" && !takenSymbols.has(symbol);

  return (
    tokenOfMint(mint) ?? {
      mint,
      symbol: unique ? symbol : mint,
      name: named?.name ?? "Token",
      decimals,
      color: "indigo",
      uri: named?.uri,
    }
  );
}

/// The symbols that more than one unlisted mint claims, and every listed token's symbol.
function takenSymbols(names: Map<string, MintName>): Set<string> {
  const claims = [...names.values()].map((name) => name.symbol);
  const repeated = claims.filter((symbol, at) => claims.indexOf(symbol) !== at);

  return new Set([...Object.values(TOKENS).map((token) => token.symbol), ...repeated]);
}

/// The vault's own accounts in one read: the vault, and the accounts that this page created for it.
async function ownAccounts(vault: string) {
  const created = createdAccounts(vault);
  const [own = null, ...rest] = await multipleAccounts([vault, ...created]);

  return {
    lamports: own?.lamports ?? 0,
    collectibles: created.flatMap(
      (address, at) => collectibleAt(address, rest[at] ?? null, vault) ?? []
    ),
  };
}

/// `validators` names the vote accounts that the vault's stakes delegate to. The reads of the
/// registry that `offered` lists value the positions.
export async function readVault(
  vault: string,
  offered: Offered,
  validators: Validator[]
): Promise<VaultReading> {
  const [{ lamports, collectibles }, balances, stakes, places] = await Promise.all([
    ownAccounts(vault),
    tokenBalances(vault),
    readStakes(offered, vault, validators),
    placesOf(offered, vault),
  ]);
  const unlisted = balances.filter((balance) => tokenOfMint(balance.mint) === undefined);
  const [positions, { names, nfts }] = await Promise.all([
    valuePositions(places, vault, balances),
    mintFacts(unlisted.map((balance) => balance.mint)),
  ]);
  const notHoldings = new Set([...positions.hidden, ...nfts.map((nft) => nft.asset)]);

  const tokens = balances
    .filter((balance) => !notHoldings.has(balance.mint))
    .map((balance) => ({
      ...tokenInfo(balance.mint, balance.decimals, names, takenSymbols(names)),
      amount: balance.amount,
      units: balance.units.toString(),
    }));

  const sol = { ...TOKENS.SOL, amount: lamports / LAMPORTS_PER_SOL, units: String(lamports) };

  return {
    holdings: [sol, ...tokens],
    earn: positions.earn,
    liquid: positions.liquid,
    stakes,
    collectibles: [...collectibles, ...nfts],
  };
}
