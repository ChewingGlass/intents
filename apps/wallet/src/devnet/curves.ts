// Pump.fun bonding curves on devnet. A coin is a mint whose curve account Pump.fun owns and has not
// completed. The page derives each curve's address from the mint itself.

import { fromBase58, fromBase64 } from "@sdp/intents-client/encoding";

import { z } from "zod";

import { AccountData, rpc } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";

// biome-ignore lint/security/noSecrets: a public program id.
export const PUMP_PROGRAM = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
const CURVE_SEED = new TextEncoder().encode("bonding-curve");
/// A curve's virtual token and SOL reserves follow its discriminator, and `complete` follows five
/// u64 fields.
const RESERVES_OFFSET = 8;
const COMPLETE_OFFSET = 48;

export interface Curve {
  mint: string;
  virtualTokens: bigint;
  virtualLamports: bigint;
}

export async function curveAddress(mint: string): Promise<string> {
  return programAddress(PUMP_PROGRAM, [CURVE_SEED, fromBase58(mint)]);
}

/// The open curve of each mint that has one. A mint with no curve, or a completed one, is left out.
export async function curvesOf(mints: string[]): Promise<Curve[]> {
  if (mints.length === 0) return [];

  const addresses = await Promise.all(mints.map(curveAddress));
  const { value } = await rpc(
    "getMultipleAccounts",
    [addresses, { encoding: "base64", commitment: "confirmed" }],
    z.object({ value: z.array(AccountData) })
  );

  return mints.flatMap((mint, index) => {
    const account = value[index];
    if (account?.owner !== PUMP_PROGRAM) return [];

    const data = fromBase64(account.data[0]);
    if (data.length <= COMPLETE_OFFSET || data[COMPLETE_OFFSET] !== 0) return [];

    const view = new DataView(data.buffer, data.byteOffset, data.byteLength);

    return [
      {
        mint,
        virtualTokens: view.getBigUint64(RESERVES_OFFSET, true),
        virtualLamports: view.getBigUint64(RESERVES_OFFSET + 8, true),
      },
    ];
  });
}
