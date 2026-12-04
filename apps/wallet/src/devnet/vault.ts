// The vault as the wallet shows it, read from devnet. A Kamino Lend collateral token is a position,
// and a Token Metadata NFT is a collectible. Neither is a holding.

import { fromBase64 } from "@sdp/intents-client/encoding";
import type { Collectible } from "@/data";

import { collectibleAt } from "@/devnet/collectibles";
import { createdAccounts } from "@/devnet/created";
import { curvesOf } from "@/devnet/curves";
import { type MintName, mintFacts, type TokenBalance, tokenBalances } from "@/devnet/holdings";
import { liquidStakeValue, reserveValue } from "@/devnet/quotes";
import { LAMPORTS_PER_SOL, multipleAccounts, type RawAccount } from "@/devnet/rpc";
import { stakeAddresses, stakeAt } from "@/devnet/stakes";
import {
  type EarnPosition,
  type LendReserve,
  type LiquidStake,
  reserveOfCollateral,
  STAKE_POOLS,
  type StakePosition,
  type Validator,
} from "@/positions";
import { COIN_DECIMALS, type Coin } from "@/pump";
import { type Holding, type MintableToken, TOKENS, type TokenInfo, tokenOfMint } from "@/tokens";

export interface VaultReading {
  holdings: Holding[];
  earn: EarnPosition[];
  stakes: StakePosition[];
  liquid: LiquidStake[];
  collectibles: Collectible[];
  coins: Coin[];
  /** The held mints whose mint authority is the vault. */
  mintable: MintableToken[];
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

const CLOCK = "SysvarC1ock11111111111111111111111111111111";
/// The epoch in the Clock sysvar, after the slot and the epoch's start time.
const CLOCK_EPOCH = 16;

/// The vault's own accounts in one read: the vault, the clock, its stake addresses, and the
/// accounts that this page created for it.
async function ownAccounts(vault: string, validators: Validator[]) {
  const stakes = await stakeAddresses(vault);
  const created = createdAccounts(vault);
  const [own = null, clock = null, ...rest] = await multipleAccounts([
    vault,
    CLOCK,
    ...stakes,
    ...created,
  ]);
  const at = (addresses: string[], from: number) =>
    addresses.map((address, index) => ({ address, account: rest[from + index] ?? null }));
  const epoch = epochOf(clock);

  return {
    sol: (own?.lamports ?? 0) / LAMPORTS_PER_SOL,
    stakes: at(stakes, 0).flatMap(
      ({ address, account }) => stakeAt(address, account, epoch, validators) ?? []
    ),
    collectibles: at(created, stakes.length).flatMap(
      ({ address, account }) => collectibleAt(address, account, vault) ?? []
    ),
  };
}

function epochOf(clock: RawAccount | null): bigint {
  const data = clock === null ? new Uint8Array() : fromBase64(clock.data[0]);

  return data.length < CLOCK_EPOCH + 8
    ? 0n
    : new DataView(data.buffer, data.byteOffset).getBigUint64(CLOCK_EPOCH, true);
}

/// `validators` names the vote accounts that the vault's stakes delegate to.
export async function readVault(vault: string, validators: Validator[]): Promise<VaultReading> {
  const [{ sol, stakes, collectibles }, balances] = await Promise.all([
    ownAccounts(vault, validators),
    tokenBalances(vault),
  ]);
  const [earn, liquid, curves] = await Promise.all([
    earnPositions(balances),
    liquidStakes(balances),
    curvesOf(balances.map((balance) => balance.mint)),
  ]);
  const unnamed = balances.filter(
    (balance) =>
      reserveOfCollateral(balance.mint) === undefined && tokenOfMint(balance.mint) === undefined
  );
  const { names, mintable, nfts } = await mintFacts(
    unnamed.map((balance) => balance.mint),
    vault
  );

  const nftMints = new Set(nfts.map((nft) => nft.asset));

  const tokens = balances
    .filter(
      (balance) => reserveOfCollateral(balance.mint) === undefined && !nftMints.has(balance.mint)
    )
    .map((balance) => ({
      ...tokenInfo(balance.mint, balance.decimals, names, takenSymbols(names)),
      amount: balance.amount,
    }));

  return {
    holdings: [{ ...TOKENS.SOL, amount: sol }, ...tokens],
    earn,
    liquid,
    stakes,
    collectibles: [...collectibles, ...nfts],
    mintable,
    coins: curves.flatMap((curve) => {
      const holding = tokens.find((token) => token.mint === curve.mint);
      if (holding === undefined) return [];

      return [
        {
          symbol: holding.symbol,
          name: holding.name,
          mint: curve.mint,
          virtualSol: Number(curve.virtualLamports) / LAMPORTS_PER_SOL,
          virtualTokens: Number(curve.virtualTokens) / 10 ** COIN_DECIMALS,
        },
      ];
    }),
  };
}
