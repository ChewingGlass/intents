// The vault as the wallet shows it, read from devnet. A Kamino Lend collateral token is a position,
// not a holding.

import type { Collectible, Contact } from "@/data";
import { collectiblesOf } from "@/devnet/collectibles";
import { service } from "@/devnet/config";
import { curvesOf } from "@/devnet/curves";
import {
  type MintName,
  mintNames,
  solBalance,
  type TokenBalance,
  tokenBalances,
} from "@/devnet/holdings";
import { liquidStakeValue, reserveValue } from "@/devnet/quotes";
import { LAMPORTS_PER_SOL } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { stakesOf } from "@/devnet/stakes";
import {
  type EarnPosition,
  type LendReserve,
  type LiquidStake,
  reserveOfCollateral,
  STAKE_POOLS,
  type StakePosition,
  type Validator,
} from "@/positions";
import type { Coin } from "@/pump";
import { type Holding, TOKENS, type TokenInfo, tokenOfMint } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: EarnPosition[];
  stakes: StakePosition[];
  liquid: LiquidStake[];
  collectibles: Collectible[];
  coins: Coin[];
  /// The vault's label book, which names addresses in the texts the owner signs.
  book: Contact[];
}

/// A Pump.fun coin has 6 decimals.
const COIN_UNITS = 1_000_000;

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
    }
  );
}

/// The symbols that more than one unlisted mint claims, and every listed token's symbol.
function takenSymbols(names: Map<string, MintName>): Set<string> {
  const claims = [...names.values()].map((name) => name.symbol);
  const repeated = claims.filter((symbol, at) => claims.indexOf(symbol) !== at);

  return new Set([...Object.values(TOKENS).map((token) => token.symbol), ...repeated]);
}

async function positionIn(reserve: LendReserve, shares: bigint): Promise<EarnPosition> {
  const value = await reserveValue(reserve.reserve, shares);

  return {
    asset: reserve.asset,
    shares,
    value: Number(value) / 10 ** TOKENS[reserve.asset].decimals,
  };
}

function earnPositions(balances: TokenBalance[]): Promise<EarnPosition[]> {
  return Promise.all(
    balances.flatMap((balance) => {
      const reserve = reserveOfCollateral(balance.mint);
      return reserve === undefined ? [] : [positionIn(reserve, balance.units)];
    })
  );
}

/// Each pool's liquid token that the vault holds. A pool is read only when the vault holds its token.
function liquidStakes(balances: TokenBalance[]): Promise<LiquidStake[]> {
  return Promise.all(
    STAKE_POOLS.flatMap((pool) => {
      const held = balances.find((balance) => balance.mint === pool.mint);
      if (held === undefined) return [];

      return [
        liquidStakeValue(pool, held.units).then((lamports) => ({
          pool,
          amount: held.amount,
          sol: Number(lamports) / LAMPORTS_PER_SOL,
        })),
      ];
    })
  );
}

/// `validators` names the vote accounts that the vault's stakes delegate to.
export async function readVault(vault: string, validators: Validator[]): Promise<VaultReading> {
  const [sol, balances] = await Promise.all([solBalance(vault), tokenBalances(vault)]);
  const [earn, liquid, stakes, collectibles, curves, book] = await Promise.all([
    earnPositions(balances),
    liquidStakes(balances),
    stakesOf(vault, validators),
    collectiblesOf(vault),
    curvesOf(balances.map((balance) => balance.mint)),
    serviceCall(() => service.book(vault)),
  ]);
  const unnamed = balances.filter(
    (balance) =>
      reserveOfCollateral(balance.mint) === undefined && tokenOfMint(balance.mint) === undefined
  );
  const names = await mintNames(unnamed.map((balance) => balance.mint));

  const tokens = balances
    .filter((balance) => reserveOfCollateral(balance.mint) === undefined)
    .map((balance) => ({
      ...tokenInfo(balance.mint, balance.decimals, names, takenSymbols(names)),
      amount: balance.amount,
    }));

  return {
    holdings: [{ ...TOKENS.SOL, amount: sol }, ...tokens],
    earn,
    liquid,
    stakes,
    collectibles,
    book: book.entries.map((entry) => ({
      name: entry.label,
      address: entry.address,
      kind: "person",
    })),
    coins: curves.flatMap((curve) => {
      const holding = tokens.find((token) => token.mint === curve.mint);
      if (holding === undefined) return [];

      return [
        {
          symbol: holding.symbol,
          name: holding.name,
          mint: curve.mint,
          virtualSol: Number(curve.virtualLamports) / LAMPORTS_PER_SOL,
          virtualTokens: Number(curve.virtualTokens) / COIN_UNITS,
        },
      ];
    }),
  };
}
