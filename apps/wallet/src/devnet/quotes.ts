// The least each trade receives, read from the pool it trades with. A trade signs for this amount,
// less a margin, so a price that moves against it fails onchain and moves nothing.

import { fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { type Curve, curvesOf } from "@/devnet/curves";
import { fail } from "@/devnet/errors";
import { AccountData, rpc } from "@/devnet/rpc";

/// The margin under the quote that a signed minimum allows.
const SLIPPAGE = 0.01;

/// An SPL stake pool's `total_lamports` and `pool_token_supply`, which follow its account type,
/// six addresses, a bump, and four more addresses.
const STAKE_POOL_TOTALS_OFFSET = 258;

async function accountBytes(address: string, offset: number, length: number): Promise<Uint8Array> {
  const { value } = await rpc(
    "getAccountInfo",
    [address, { encoding: "base64", dataSlice: { offset, length }, commitment: "confirmed" }],
    z.object({ value: AccountData })
  );
  if (value === null)
    return fail({ kind: "notOnDevnet", reason: `${address} does not exist on devnet` });

  return fromBase64(value.data[0]);
}

/// The pool tokens that depositing `lamports` mints at least, less the margin.
export async function stakePoolMinimum(pool: string, lamports: bigint): Promise<bigint> {
  const bytes = await accountBytes(pool, STAKE_POOL_TOTALS_OFFSET, 16);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const total = view.getBigUint64(0, true);
  const supply = view.getBigUint64(8, true);
  if (total === 0n) return fail({ kind: "notOnDevnet", reason: "the stake pool holds no SOL" });

  const quoted = (lamports * supply) / total;

  return (quoted * BigInt(Math.round((1 - SLIPPAGE) * 10_000))) / 10_000n;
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
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const virtualTokens = view.getBigUint64(0, true);
  const virtualSol = view.getBigUint64(8, true);
  const feeBps = view.getBigUint64(PUMP_FEE_OFFSET - PUMP_RESERVES_OFFSET, true);

  const spent = (lamports * (10_000n - feeBps)) / 10_000n;
  const quoted = virtualTokens - (virtualSol * virtualTokens) / (virtualSol + spent);

  return (quoted * BigInt(Math.round((1 - LAUNCH_MARGIN) * 10_000))) / 10_000n;
}

async function pumpFeeBps(): Promise<bigint> {
  const bytes = await accountBytes(PUMP_GLOBAL, PUMP_FEE_OFFSET, 8);

  return new DataView(bytes.buffer, bytes.byteOffset, 8).getBigUint64(0, true);
}

function lessMargin(amount: bigint): bigint {
  return (amount * BigInt(Math.round((1 - LAUNCH_MARGIN) * 10_000))) / 10_000n;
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
  const spent = (lamports * (10_000n - feeBps)) / 10_000n;
  const quoted =
    curve.virtualTokens -
    (curve.virtualLamports * curve.virtualTokens) / (curve.virtualLamports + spent);

  return lessMargin(quoted);
}

/// The lamports that selling `tokens` base units to the coin's curve receives at least.
export async function curveSellMinimum(mint: string, tokens: bigint): Promise<bigint> {
  const [curve, feeBps] = await Promise.all([openCurve(mint), pumpFeeBps()]);
  const gross =
    curve.virtualLamports -
    (curve.virtualLamports * curve.virtualTokens) / (curve.virtualTokens + tokens);

  return lessMargin((gross * (10_000n - feeBps)) / 10_000n);
}

/// Marinade's `msol_price`: SOL per mSOL in 32-bit fixed point, after the state's liquidity pool.
const MARINADE_PRICE_OFFSET = 512;

/// The mSOL that depositing `lamports` into Marinade mints at least, less the margin.
export async function marinadeMinimum(state: string, lamports: bigint): Promise<bigint> {
  const bytes = await accountBytes(state, MARINADE_PRICE_OFFSET, 8);
  const price = new DataView(bytes.buffer, bytes.byteOffset, 8).getBigUint64(0, true);
  if (price === 0n) return fail({ kind: "notOnDevnet", reason: "Marinade reports no mSOL price" });

  const quoted = (lamports << 32n) / price;

  return (quoted * BigInt(Math.round((1 - SLIPPAGE) * 10_000))) / 10_000n;
}

/// A decimal as base units, rounded down.
export function units(decimalText: string, decimals: number): bigint {
  const [whole = "0", fraction = ""] = decimalText.split(".");

  return (
    BigInt(whole) * 10n ** BigInt(decimals) +
    BigInt((fraction + "0".repeat(decimals)).slice(0, decimals) || "0")
  );
}
