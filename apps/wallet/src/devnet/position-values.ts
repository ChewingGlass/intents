// What the vault's positions are worth now, for the positions view: a liquid staking pool's rate
// and a Kamino Lend reserve's totals. No action reads these. A quote comes from the registry.

import { fromBase64 } from "@sdp/intents-client/encoding";

import { readU64, readU128 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import type { StakePool } from "@/positions";

/// An SPL stake pool's `total_lamports` and `pool_token_supply`, which follow its account type,
/// three addresses, a bump, and five more addresses.
const STAKE_POOL_TOTALS_OFFSET = 258;

async function accountBytes(address: string, offset: number, length: number): Promise<Uint8Array> {
  const account = await accountInfo(address, { offset, length });
  if (account === null)
    return fail({ kind: "notOnDevnet", reason: `${address} does not exist on devnet` });

  return fromBase64(account.data[0]);
}

/// SOL per pool token, as a ratio of lamports to the pool token's base units.
interface PoolRate {
  lamports: bigint;
  tokens: bigint;
}

async function stakePoolRate(pool: string): Promise<PoolRate> {
  const bytes = await accountBytes(pool, STAKE_POOL_TOTALS_OFFSET, 16);
  const lamports = readU64(bytes, 0);
  const tokens = readU64(bytes, 8);
  if (lamports === 0n || tokens === 0n)
    return fail({ kind: "notOnDevnet", reason: "the stake pool holds no SOL" });

  return { lamports, tokens };
}

/// Marinade's `msol_price`: SOL per mSOL in 32-bit fixed point, after the state's liquidity pool.
const MARINADE_PRICE_OFFSET = 512;

/// Marinade states the mSOL price in lamports, as a 2^32 fixed-point number.
async function marinadeRate(state: string): Promise<PoolRate> {
  const price = readU64(await accountBytes(state, MARINADE_PRICE_OFFSET, 8), 0);
  if (price === 0n) return fail({ kind: "notOnDevnet", reason: "Marinade reports no mSOL price" });

  return { lamports: price, tokens: 1n << 32n };
}

/// The lamports that `tokens` of the pool's liquid token are worth now.
export async function liquidStakeValue(pool: StakePool, tokens: bigint): Promise<bigint> {
  const rate = await (pool.token === "mSOL"
    ? marinadeRate(pool.address)
    : stakePoolRate(pool.address));

  return (tokens * rate.lamports) / rate.tokens;
}

/// A Kamino Lend reserve's `ReserveLiquidity` from `total_available_amount` through
/// `pending_referrer_fees_sf` (klend-interface 0.6.0), and its collateral supply. Each `_sf` field is
/// a u128 scaled by 2^60.
const RESERVE_AVAILABLE_OFFSET = 224;
const RESERVE_LIQUIDITY_LEN = 168;
const BORROWED_SF = 8;
const FEES_SF = [120, 136, 152];
const RESERVE_COLLATERAL_SUPPLY_OFFSET = 2592;

interface ReserveTotals {
  liquidity: bigint;
  supply: bigint;
}

async function reserveTotals(reserve: string): Promise<ReserveTotals> {
  const [liquid, collateral] = await Promise.all([
    accountBytes(reserve, RESERVE_AVAILABLE_OFFSET, RESERVE_LIQUIDITY_LEN),
    accountBytes(reserve, RESERVE_COLLATERAL_SUPPLY_OFFSET, 8),
  ]);
  const fees = FEES_SF.reduce((sum, at) => sum + readU128(liquid, at), 0n);
  const supply = readU64(collateral, 0);
  if (supply === 0n)
    return fail({ kind: "notOnDevnet", reason: "the reserve has no collateral supply" });

  // What the reserve holds and lends, less its fees, as the kamino builder's `total_liquidity`.
  const scaled = (readU64(liquid, 0) << 60n) + readU128(liquid, BORROWED_SF) - fees;
  return { liquidity: scaled >> 60n, supply };
}

/// The asset that `shares` of the reserve's collateral redeem for now, in base units.
export async function reserveValue(reserve: string, shares: bigint): Promise<bigint> {
  const totals = await reserveTotals(reserve);

  return (shares * totals.liquidity) / totals.supply;
}
