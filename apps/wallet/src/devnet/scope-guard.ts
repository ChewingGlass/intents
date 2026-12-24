// What a scope guard's config enforces, read from the guard program's `ConfigV1` account
// (programs/core/scope-guard/src/state/config.rs).

import { base58 } from "@intents/client/encoding";
import type { PageAccount } from "@intents/client/page-account";
import { type GuardTarget, SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";

import { dataView } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { mintDecimals } from "@/devnet/holdings";
import { readAccount } from "@/devnet/rpc";
import { withDecimals } from "@/devnet/scope-limits";
import { SOL_MINT } from "@/tokens";

/// The Anchor discriminator of `ConfigV1`.
const CONFIG_TAG = Uint8Array.of(0x54, 0xec, 0x0b, 0xdd, 0x03, 0x17, 0x2f, 0x08);
const CONFIG_VERSION = 1;
const CONFIG_LENGTH = 752;
const VERSION_OFFSET = 8;
const MINT_COUNT_OFFSET = 9;
const TIMING_COUNT_OFFSET = 10;
const MINTS_OFFSET = 48;
const MINT_LENGTH = 48;
const MAX_MINTS = 8;
const WINDOW_OFFSET = 32;
const MODE_OFFSET = 36;
const LIMIT_OFFSET = 40;
const PERCENT_DECIMALS = 2;

const MODES: Readonly<Record<number, GuardCap["mode"]>> = { 1: "amount", 2: "percent" };

export interface GuardCap {
  mint: string;
  windowSeconds: number;
  mode: "amount" | "percent";
  /// Base units for an amount, and hundredths of a percent for a percent.
  limit: bigint;
}

export interface GuardConfig {
  caps: GuardCap[];
  /// How many intents have a delay or a cooldown.
  timingCount: number;
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The scope guard's config account is invalid." });
}

export function parseGuardConfig({ owner, data }: PageAccount): GuardConfig {
  const mintCount = data[MINT_COUNT_OFFSET];
  const timingCount = data[TIMING_COUNT_OFFSET];
  if (
    owner !== SCOPE_GUARD_PROGRAM ||
    data.length !== CONFIG_LENGTH ||
    !CONFIG_TAG.every((byte, index) => data[index] === byte) ||
    data[VERSION_OFFSET] !== CONFIG_VERSION ||
    mintCount === undefined ||
    mintCount > MAX_MINTS ||
    timingCount === undefined
  )
    return malformed();

  const view = dataView(data);

  return {
    timingCount,
    caps: Array.from({ length: mintCount }, (_, slot) => {
      const at = MINTS_OFFSET + slot * MINT_LENGTH;

      return {
        mint: base58(data.subarray(at, at + WINDOW_OFFSET)),
        windowSeconds: view.getUint32(at + WINDOW_OFFSET, true),
        mode: MODES[view.getUint8(at + MODE_OFFSET)] ?? malformed(),
        limit: view.getBigUint64(at + LIMIT_OFFSET, true),
      };
    }),
  };
}

function capText(cap: GuardCap, decimals: number): string {
  const token = cap.mint === SOL_MINT ? "SOL" : cap.mint;
  const most =
    cap.mode === "amount"
      ? `${withDecimals(cap.limit, decimals)} ${token}`
      : `${withDecimals(cap.limit, PERCENT_DECIMALS)}% of the ${token}`;

  return `At most ${most} leaves in ${cap.windowSeconds} seconds.`;
}

/// The config as sentences. `decimals` holds the decimals of each capped mint.
export function guardTexts(config: GuardConfig, decimals: ReadonlyMap<string, number>): string[] {
  const { caps, timingCount } = config;
  const timing =
    timingCount === 0
      ? []
      : [
          `It sets a delay or a cooldown on ${timingCount === 1 ? "1 intent" : `${timingCount} intents`}.`,
        ];

  return [
    ...caps.map((cap) => capText(cap, decimals.get(cap.mint) ?? 0)),
    caps.length === 0 ? "It lets no token leave." : "It refuses every other token.",
    ...timing,
  ];
}

/// What `guard` enforces, or nothing for a guard program that the page does not know.
export async function readGuardTexts(guard: GuardTarget): Promise<string[]> {
  if (guard.program !== SCOPE_GUARD_PROGRAM) return [];

  const account = await readAccount(guard.config);
  if (account === null)
    return fail({ kind: "wallet", reason: "The scope guard's config account is missing." });

  const config = parseGuardConfig(account);
  const decimals = await Promise.all(
    config.caps.map(async ({ mint }) => [mint, await mintDecimals(mint)] as const)
  );

  return guardTexts(config, new Map(decimals));
}
