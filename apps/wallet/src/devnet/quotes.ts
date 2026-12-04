// The least each trade receives, read from the pool it trades with. A trade signs for this amount,
// less a margin, so a price that moves against it fails onchain and moves nothing.

import { fromBase64 } from "@sdp/intents-client/encoding";

import { rpc } from "@/devnet/rpc";

/// The margin under the quote that a signed minimum allows.
const SLIPPAGE = 0.01;

/// An SPL stake pool's `total_lamports` and `pool_token_supply`, which follow its account type,
/// six addresses, a bump, and four more addresses.
const STAKE_POOL_TOTALS_OFFSET = 258;

async function accountBytes(address: string, offset: number, length: number): Promise<Uint8Array> {
  const { value } = await rpc<{ value: { data: [string, string] } | null }>("getAccountInfo", [
    address,
    { encoding: "base64", dataSlice: { offset, length }, commitment: "confirmed" },
  ]);
  if (value === null) throw new Error(`${address} does not exist on devnet`);

  return fromBase64(value.data[0]);
}

/// The pool tokens that depositing `lamports` mints at least, less the margin.
export async function stakePoolMinimum(pool: string, lamports: bigint): Promise<bigint> {
  const bytes = await accountBytes(pool, STAKE_POOL_TOTALS_OFFSET, 16);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const total = view.getBigUint64(0, true);
  const supply = view.getBigUint64(8, true);
  if (total === 0n) throw new Error("the stake pool holds no SOL");

  const quoted = (lamports * supply) / total;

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
