// The least each trade receives, read from the pool it trades with. A trade signs for this amount,
// less a margin, so a price that moves against it fails onchain and moves nothing.

import { fromBase64 } from "@sdp/intents-client/encoding";

import { dataView, readU64, readU128 } from "@/devnet/bytes";
import { type Curve, curvesOf } from "@/devnet/curves";
import { fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import type { StakePool } from "@/positions";

/// The margin under the quote that a signed minimum allows.
const SLIPPAGE = 0.01;

/// `amount` less `margin`, a fraction such as `0.01`.
function lessMargin(amount: bigint, margin: number): bigint {
  return (amount * BigInt(Math.round((1 - margin) * 10_000))) / 10_000n;
}

function lessFee(amount: bigint, feeBps: bigint): bigint {
  return (amount * (10_000n - feeBps)) / 10_000n;
}

/// What a constant-product curve pays out of `reserveOut` for `paidIn` into `reserveIn`.
function curveOut(reserveIn: bigint, reserveOut: bigint, paidIn: bigint): bigint {
  return reserveOut - (reserveIn * reserveOut) / (reserveIn + paidIn);
}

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

/// The pool tokens that depositing `lamports` mints at least, less the margin.
export async function stakePoolMinimum(pool: string, lamports: bigint): Promise<bigint> {
  const rate = await stakePoolRate(pool);

  return lessMargin((lamports * rate.tokens) / rate.lamports, SLIPPAGE);
}

// biome-ignore lint/security/noSecrets: Pump.fun's public Global account.
const PUMP_GLOBAL = "4wTV1YmiEkRvAtNtsSGPtUrqRYQMe5SKy2uB4Jjaxnjf";
/// Global's initial virtual token and SOL reserves, then its fee in basis points, after its
/// discriminator, a flag and two addresses.
const PUMP_RESERVES_OFFSET = 73;
const PUMP_FEE_OFFSET = 105;
/// Pump.fun adds creator and protocol fees on top of Global's fee. The margin covers them and a
/// price that moves before the trade lands.
const LAUNCH_MARGIN = 0.05;

/// The base units of a new coin that a first buy of `lamports` receives at least, from Global's
/// starting curve.
export async function launchMinimum(lamports: bigint): Promise<bigint> {
  const bytes = await accountBytes(
    PUMP_GLOBAL,
    PUMP_RESERVES_OFFSET,
    PUMP_FEE_OFFSET + 8 - PUMP_RESERVES_OFFSET
  );
  const virtualTokens = readU64(bytes, 0);
  const virtualSol = readU64(bytes, 8);
  const feeBps = readU64(bytes, PUMP_FEE_OFFSET - PUMP_RESERVES_OFFSET);
  const quoted = curveOut(virtualSol, virtualTokens, lessFee(lamports, feeBps));

  return lessMargin(quoted, LAUNCH_MARGIN);
}

async function pumpFeeBps(): Promise<bigint> {
  return readU64(await accountBytes(PUMP_GLOBAL, PUMP_FEE_OFFSET, 8), 0);
}

async function openCurve(mint: string): Promise<Curve> {
  const [curve] = await curvesOf([mint]);
  if (curve === undefined)
    return fail({ kind: "notOnDevnet", reason: "the coin has no open Pump.fun curve" });

  return curve;
}

/// The coin's base units that spending `lamports` on its curve receives at least.
export async function curveBuyMinimum(mint: string, lamports: bigint): Promise<bigint> {
  const [curve, feeBps] = await Promise.all([openCurve(mint), pumpFeeBps()]);
  const quoted = curveOut(curve.virtualLamports, curve.virtualTokens, lessFee(lamports, feeBps));

  return lessMargin(quoted, LAUNCH_MARGIN);
}

/// The lamports that selling `tokens` base units to the coin's curve receives at least.
export async function curveSellMinimum(mint: string, tokens: bigint): Promise<bigint> {
  const [curve, feeBps] = await Promise.all([openCurve(mint), pumpFeeBps()]);
  const gross = curveOut(curve.virtualTokens, curve.virtualLamports, tokens);

  return lessMargin(lessFee(gross, feeBps), LAUNCH_MARGIN);
}

/// Marinade's `msol_price`: SOL per mSOL in 32-bit fixed point, after the state's liquidity pool.
const MARINADE_PRICE_OFFSET = 512;

/// Marinade states the mSOL price in lamports, as a 2^32 fixed-point number.
async function marinadeRate(state: string): Promise<PoolRate> {
  const price = readU64(await accountBytes(state, MARINADE_PRICE_OFFSET, 8), 0);
  if (price === 0n) return fail({ kind: "notOnDevnet", reason: "Marinade reports no mSOL price" });

  return { lamports: price, tokens: 1n << 32n };
}

/// The mSOL that depositing `lamports` into Marinade mints at least, less the margin.
export async function marinadeMinimum(state: string, lamports: bigint): Promise<bigint> {
  const rate = await marinadeRate(state);

  return lessMargin((lamports * rate.tokens) / rate.lamports, SLIPPAGE);
}

/// The lamports that `tokens` of the pool's liquid token are worth now.
export async function liquidStakeValue(pool: StakePool, tokens: bigint): Promise<bigint> {
  const rate = await (pool.token === "mSOL"
    ? marinadeRate(pool.address)
    : stakePoolRate(pool.address));

  return (tokens * rate.lamports) / rate.tokens;
}

/// A Whirlpool's fee rate in millionths, then its liquidity, then its square-root price in Q64.64.
const WHIRLPOOL_FEE_OFFSET = 45;
const WHIRLPOOL_SQRT_PRICE_OFFSET = 65;
/// A swap can cross ticks, so its minimum allows more than a curve trade does.
const SWAP_MARGIN = 0.02;

/// The base units that swapping `amount` in a Whirlpool receives at least, from the pool's price
/// and fee less the margin. `sellsA` says whether the swap sells the pool's mint A.
export async function whirlpoolMinimum(
  pool: string,
  sellsA: boolean,
  amount: bigint
): Promise<bigint> {
  const bytes = await accountBytes(
    pool,
    WHIRLPOOL_FEE_OFFSET,
    WHIRLPOOL_SQRT_PRICE_OFFSET + 16 - WHIRLPOOL_FEE_OFFSET
  );
  const feeMillionths = BigInt(dataView(bytes).getUint16(0, true));
  const sqrtPrice = readU128(bytes, WHIRLPOOL_SQRT_PRICE_OFFSET - WHIRLPOOL_FEE_OFFSET);
  if (sqrtPrice === 0n) return fail({ kind: "notOnDevnet", reason: "the pool holds no price" });

  const priceX128 = sqrtPrice * sqrtPrice;
  const afterFee = (amount * (1_000_000n - feeMillionths)) / 1_000_000n;
  const quoted = sellsA ? (afterFee * priceX128) >> 128n : (afterFee << 128n) / priceX128;

  return lessMargin(quoted, SWAP_MARGIN);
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

/// The collateral that depositing `amount` mints at least, less the margin.
export async function reserveDepositMinimum(reserve: string, amount: bigint): Promise<bigint> {
  const totals = await reserveTotals(reserve);

  return lessMargin((amount * totals.supply) / totals.liquidity, SLIPPAGE);
}

export interface Redemption {
  shares: bigint;
  minAmount: bigint;
}

/// The collateral that withdrawing `amount` burns, at most `held`, and the asset it returns at least.
export async function reserveRedemption(
  reserve: string,
  amount: bigint,
  held: bigint
): Promise<Redemption> {
  const totals = await reserveTotals(reserve);
  const needed = (amount * totals.supply + totals.liquidity - 1n) / totals.liquidity;
  const shares = needed < held ? needed : held;

  return {
    shares,
    minAmount: lessMargin((shares * totals.liquidity) / totals.supply, SLIPPAGE),
  };
}

/// The asset that `shares` of the reserve's collateral redeem for now, in base units.
export async function reserveValue(reserve: string, shares: bigint): Promise<bigint> {
  const totals = await reserveTotals(reserve);

  return (shares * totals.liquidity) / totals.supply;
}

/// A decimal as base units, rounded down.
export function units(decimalText: string, decimals: number): bigint {
  const [whole = "0", fraction = ""] = decimalText.split(".");

  return (
    BigInt(whole) * 10n ** BigInt(decimals) +
    BigInt((fraction + "0".repeat(decimals)).slice(0, decimals) || "0")
  );
}
